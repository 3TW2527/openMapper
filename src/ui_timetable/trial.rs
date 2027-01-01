//! New times tried: what a trip, a line or the whole map would take by the settings, beside what
//! the map has, the user's own pace and an AI bus's. All of it is reckoned on copies; the map
//! changes when "Apply" is clicked, in one step to undo.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};

use super::*;
use crate::timetable::retime::{self, Late, Left, Room, Row, Trial, Way};

/// The colours of the four times: in the map, new, the user's, an AI bus's.
fn colours() -> [Color32; 4] {
    if pal().light {
        [pal().text_dim, Color32::from_rgb(0x25, 0x7d, 0xe0), Color32::from_rgb(0x00, 0xb8, 0x94), Color32::from_rgb(0xf4, 0x72, 0x30)]
    } else {
        [pal().text_dim, Color32::from_rgb(0x33, 0x8c, 0xed), Color32::from_rgb(0x00, 0xa8, 0x88), Color32::from_rgb(0xe7, 0x66, 0x24)]
    }
}

fn names() -> [&'static str; 4] {
    [tr("Now", "Сейчас"), tr("New", "Новое"), tr("You", "Вы"), tr("AI", "ИИ")]
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
enum Scope {
    Trip,
    Line,
    #[default]
    Map,
}

type Found = (Vec<Way>, Vec<(String, Left)>);

/// What the ways were found for: the count of changes, the roads, top speed and traffic.
type Made = (u64, u64, u64, u64);

/// The window and what was found for it.
#[derive(Default)]
pub(super) struct Trying {
    open: bool,
    scope: Scope,
    search: Option<(Receiver<Found>, Arc<AtomicUsize>, usize)>,
    found: Option<Found>,
    made: Option<Made>,
    calls: HashMap<i64, usize>,
    /// Trips ticked off, and the stops to wait at chosen by hand (None: none).
    off: HashSet<String>,
    waits: HashMap<String, Option<usize>>,
    opened: Option<String>,
    view: Option<(u64, View)>,
    /// What the last click did.
    said: Option<String>,
}

/// The table, worked out for the settings, the ticks and what is shown.
#[derive(Default)]
struct View {
    rows: Vec<Row>,
    left: Vec<(String, Left)>,
    /// The timetable line each trip runs on, and the buses it needs by weekday, now and then.
    line: HashMap<String, String>,
    buses: HashMap<String, ([usize; 7], [usize; 7])>,
    late: Vec<Late>,
}

impl Trying {
    pub fn show(&mut self) {
        self.open = true;
        self.said = None;
    }

    /// For another map.
    pub fn afresh(&self) -> Trying {
        Trying { open: self.open, scope: self.scope, ..Default::default() }
    }
}

fn why(l: Left) -> &'static str {
    match l {
        Left::NoStops => tr("fewer than two stops", "меньше двух остановок"),
        Left::NoWay => tr("no way drawn (type 2, by station links)", "путь не проложен (тип 2, по связям остановок)"),
        Left::Broken => tr("its way is broken", "путь с разрывом"),
    }
}

/// Minutes to one decimal.
fn tenth(m: f64) -> String {
    format!("{m:.1}")
}

fn most(b: &[usize; 7]) -> usize {
    b.iter().copied().max().unwrap_or(0)
}

impl TimetableUi {
    fn made_for(&self, doc: &Document) -> Made {
        let d = self.trial().driving;
        (doc.timetable.edit, self.net_key, d.top.to_bits(), d.traffic.to_bits())
    }

    /// The ways of all trips found and reckoned, off the window's thread.
    fn reckon(&mut self, doc: &Document) {
        let Some(find) = self.finder(doc) else { return };
        let d = self.trial().driving;
        let (tx, rx) = channel();
        let done = Arc::new(AtomicUsize::new(0));
        let count = done.clone();
        self.trying.calls = retime::calls_a_day(&doc.timetable);
        (self.trying.found, self.trying.view, self.trying.made) = (None, None, Some(self.made_for(doc)));
        self.trying.search = Some((rx, done, find.tt.trips.len()));
        std::thread::spawn(move || {
            let (mut ways, mut left) = (Vec::new(), Vec::new());
            for t in &find.tt.trips {
                match retime::way(&find.net, &find.tt, &t.name, &d, || find.way(t)) {
                    Ok(w) => ways.push(w),
                    Err(l) => left.push((t.name.clone(), l)),
                }
                count.fetch_add(1, Ordering::Relaxed);
            }
            let _ = tx.send((ways, left));
        });
    }

    /// The trips the table is for (None: all).
    fn in_scope(&self, tt: &Timetable) -> Option<HashSet<String>> {
        match self.trying.scope {
            Scope::Map => None,
            Scope::Trip => Some(self.trip.iter().map(|t| lower(t)).collect()),
            Scope::Line => {
                let own = || tt.trip(self.trip.as_deref()?).map(|t| t.line.trim().to_string());
                match self.line.as_ref().and_then(|l| tt.lines.iter().find(|x| &x.name == l)) {
                    Some(l) => Some(line_trips(tt, l).iter().map(|t| lower(t)).collect()),
                    None => Some(own().into_iter().flat_map(|l| tt.trips.iter().filter(move |t| t.line.trim().eq_ignore_ascii_case(&l))).map(|t| lower(&t.name)).collect()),
                }
            }
        }
    }

    /// What the table shows, from the ways found and the settings as they are.
    fn view_of(&self, tt: &Timetable, trial: &Trial) -> View {
        let Some((ways, left)) = &self.trying.found else { return View::default() };
        let scope = self.in_scope(tt);
        let inside = |t: &str| scope.as_ref().is_none_or(|s| s.contains(&lower(t)));
        let stops: HashMap<i64, &MapStop> = self.stops.iter().map(|s| (s.id, s)).collect();
        let room = |id: i64| stops.get(&id).map_or(Room::default(), |s| {
            let name = s.name.to_lowercase();
            Room { length: s.people.length, hub: s.kind == crate::stops::StopKind::Terminus || name.contains("interchange") || name.contains("terminus") }
        });
        let mut rows: Vec<Row> = ways.iter().filter(|w| inside(&w.trip)).filter_map(|w| retime::row(tt, w, trial, self.trying.waits.get(&lower(&w.trip)).copied(), &room, &self.trying.calls)).collect();
        rows.sort_by(|a, b| (b.new_total() - b.now_total()).abs().total_cmp(&(a.new_total() - a.now_total()).abs()).then(a.trip.cmp(&b.trip)));
        // (only what is ticked would change)
        let used: HashMap<String, &Row> = rows.iter().map(|r| (lower(&r.trip), r)).filter(|(t, _)| !self.trying.off.contains(t)).collect();
        let new = |t: &str, k: usize| used.get(&lower(t)).and_then(|r| r.profiles.get(k).or(r.profiles.first())).map(|p| p.factor as f64);
        let slow: HashMap<String, f64> = ways.iter().filter_map(|w| {
            let t = tt.trip(&w.trip)?;
            let p = timetable::estimate::shortest(&t.profiles).cloned().unwrap_or_default();
            let mut e = w.raw.clone();
            e.stand(&timetable::estimate::calls(t.stations.len(), &p), &trial.driving, None);
            Some((lower(&w.trip), e.paced(trial.ai).total() / 60.0))
        }).collect();
        let ai = |t: &str| slow.get(&lower(t)).copied();
        let at = |id: i64| stops.get(&id).map(|s| s.pos);
        let (mut line, mut buses): (HashMap<String, (usize, String)>, HashMap<String, ([usize; 7], [usize; 7])>) = Default::default();
        for l in &tt.lines {
            let mut n: HashMap<String, usize> = HashMap::new();
            l.tours.iter().flat_map(|t| &t.trips).for_each(|x| *n.entry(lower(&x.trip)).or_default() += 1);
            if !n.keys().any(|t| inside(t)) {
                continue;
            }
            buses.insert(l.name.clone(), (retime::buses(tt, l, &|_, _| None, &ai, &at), retime::buses(tt, l, &new, &ai, &at)));
            for (t, n) in n {
                let e = line.entry(t).or_default();
                if n > e.0 {
                    *e = (n, l.name.clone());
                }
            }
        }
        let late = retime::late(tt, &new);
        let left = left.iter().filter(|x| inside(&x.0)).cloned().collect();
        View { left, line: line.into_iter().map(|(t, l)| (t, l.1)).collect(), buses, late, rows }
    }

    pub(super) fn trial_window(&mut self, ctx: &egui::Context, ed: &mut Editor) {
        if !self.trying.open {
            return;
        }
        let Some(doc) = ed.doc.as_ref() else { return };
        if let Some((rx, _, _)) = &self.trying.search {
            match rx.try_recv() {
                Ok(v) => (self.trying.found, self.trying.search) = (Some(v), None),
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Err(_) => (self.trying.found, self.trying.search) = (Some(Default::default()), None),
            }
        } else if self.trying.made.is_none() {
            self.reckon(doc);
        }
        let stale = self.trying.made != Some(self.made_for(doc));
        let mut trial = self.trial();
        // (worked out again when anything it shows changed)
        if self.trying.found.is_some() && !stale {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            serde_json::to_string(&trial).unwrap_or_default().hash(&mut h);
            (self.trying.scope, &self.trip, &self.line).hash(&mut h);
            let mut off: Vec<&String> = self.trying.off.iter().collect();
            off.sort();
            let mut waits: Vec<_> = self.trying.waits.iter().collect();
            waits.sort();
            (off, waits).hash(&mut h);
            let key = h.finish();
            if self.trying.view.as_ref().is_none_or(|v| v.0 != key) {
                self.trying.view = Some((key, self.view_of(&doc.timetable, &trial)));
            }
        }
        let (mut open, mut again, mut apply, mut export) = (true, false, false, false);
        egui::Window::new(icons::labelled(Icon::Schedule, tr("Try new times", "Примерка новых времён"))).id(egui::Id::new("tt trial")).open(&mut open).default_pos([330.0, 90.0]).default_size([1000.0, 640.0]).min_width(760.0).show(ctx, |ui| {
            ui.label(RichText::new(tr("Reckoned on a copy: the map changes only when you click Apply.", "Считается на копии: карта меняется только по кнопке «Применить».")).small().color(pal().text_dim));
            ui.horizontal_wrapped(|ui| {
                super::times::driving_fields(ui, &mut trial.driving);
                ui.label(tr("Your pace", "Ваш темп"));
                ui.add(egui::DragValue::new(&mut trial.you).range(0.3..=2.0).speed(0.01).fixed_decimals(2));
                ui.label(tr("AI pace", "Темп ИИ"));
                ui.add(egui::DragValue::new(&mut trial.ai).range(0.3..=2.0).speed(0.01).fixed_decimals(2));
                if ui.button(tr("Back to the defaults", "Вернуть исходные")).clicked() {
                    let d = trial.driving;
                    trial = Trial::default();
                    (trial.driving.top, trial.driving.traffic) = (d.top, d.traffic);
                }
            });
            ui.horizontal(|ui| {
                for (s, text) in [(Scope::Trip, tr("This trip", "Этот рейс")), (Scope::Line, tr("This line", "Эта линия")), (Scope::Map, tr("Whole map", "Вся карта"))] {
                    let there = match s {
                        Scope::Trip => self.trip.is_some(),
                        Scope::Line => self.line.is_some() || self.trip.is_some(),
                        Scope::Map => true,
                    };
                    if ui.add_enabled(there, egui::Button::selectable(self.trying.scope == s, text)).clicked() {
                        self.trying.scope = s;
                    }
                }
            });
            ui.separator();
            if let Some((_, done, n)) = &self.trying.search {
                let k = done.load(Ordering::Relaxed);
                ui.add(egui::ProgressBar::new(k as f32 / (*n).max(1) as f32).text(format!("{k} / {n} {}", tr("trips", "рейсов"))));
                return;
            }
            if stale {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("The map or the driving changed since.", "Карта или параметры движения с тех пор изменились.")).color(pal().warn));
                    again = ui.button(icons::labelled(Icon::Refresh, tr("Reckon again", "Пересчитать"))).clicked();
                });
            }
            let Some((key, view)) = self.trying.view.take() else { return };
            ui.add_enabled_ui(!stale, |ui| {
                let n = view.rows.iter().filter(|r| !self.trying.off.contains(&lower(&r.trip))).count();
                ui.horizontal(|ui| {
                    apply = ui.add_enabled(n > 0, egui::Button::new(icons::labelled(Icon::Check, &format!("{} ({n})", tr("Apply", "Применить"))))).on_hover_text(tr("The new times of the trips ticked, in one step to undo. The tours keep their departures", "Новые времена отмеченных рейсов, одним шагом отмены. Отправления выходов остаются")).clicked();
                    export = ui.button(icons::labelled(Icon::Save, tr("Export the table…", "Сохранить таблицу…"))).clicked();
                    ui.label(RichText::new(format!("{} {}", tr("Trips:", "Рейсов:"), view.rows.len())).color(pal().text_dim));
                    if let Some(s) = &self.trying.said {
                        ui.label(RichText::new(s).color(pal().text_strong));
                    }
                });
                self.warnings(ui, &view);
                self.trial_table(ui, &doc.timetable, &view);
            });
            self.trying.view = Some((key, view));
        });
        self.trial = Some(trial);
        self.trying.open = open;
        if again {
            self.reckon(doc);
        }
        if export {
            if let (Some((_, v)), Some(path)) = (&self.trying.view, rfd::FileDialog::new().add_filter("csv", &["csv"]).set_file_name("trip times.csv").set_title(tr("Export the table", "Сохранить таблицу")).save_file()) {
                self.trying.said = Some(match std::fs::write(&path, self.trial_csv(&doc.timetable, v)) {
                    Ok(()) => format!("{} {}", tr("Saved:", "Сохранено:"), path.display()),
                    Err(e) => format!("{} {e}", tr("Not saved:", "Не сохранено:")),
                });
            }
        }
        if apply {
            self.apply_trial(ed);
        }
    }

    /// What applying would bring about that is worth a look first.
    fn warnings(&self, ui: &mut egui::Ui, v: &View) {
        let warn = |ui: &mut egui::Ui, id: &str, text: String, rows: Vec<String>| {
            if rows.is_empty() {
                return;
            }
            egui::CollapsingHeader::new(coloured(icons::labelled(Icon::Warning, &text), pal().warn)).id_salt(("tt trial warn", id)).show(ui, |ui| {
                let h = ui.text_style_height(&egui::TextStyle::Body);
                egui::ScrollArea::vertical().id_salt(("tt trial warn rows", id)).max_height(130.0).auto_shrink([false, true]).show_rows(ui, h, rows.len(), |ui, range| {
                    for r in &rows[range] {
                        ui.add(egui::Label::new(r).truncate());
                    }
                });
            });
        };
        let late = v.late.iter().map(|l| format!("{} {} {}: {} » {} ({}), {} {} {}", l.line.trim(), tr("tour", "выход"), l.tour, l.trip, l.next, timetable::clock(l.departure), tr("late by", "опоздание"), tenth(l.minutes), tr("min", "мин"))).collect::<Vec<_>>();
        warn(ui, "late", format!("{} {}", tr("Departures a bus would be late for (the tours stay as they are):", "Отправления, к которым автобус опоздает (выходы остаются прежними):"), late.len()), late);
        let over = v.rows.iter().filter(|r| r.ai_over()).map(|r| format!("{}: {} {} {}, {} {}", r.trip, tr("an AI bus needs", "автобусу ИИ нужно"), tenth(r.ai.last().copied().unwrap_or(0.0)), tr("min", "мин"), tr("the map gives it", "на карте"), tenth(r.now_total()))).collect::<Vec<_>>();
        warn(ui, "over", format!("{} {}", tr("Trips that take an AI bus longer than the time in the map:", "Рейсы, где автобус ИИ едет дольше, чем задано на карте:"), over.len()), over);
        let left = v.left.iter().map(|(t, l)| format!("{t}: {}", why(*l))).collect::<Vec<_>>();
        warn(ui, "left", format!("{} {}", tr("Trips left out:", "Пропущенные рейсы:"), left.len()), left);
    }

    fn trial_table(&mut self, ui: &mut egui::Ui, tt: &Timetable, v: &View) {
        const WIDE: [f32; 10] = [22.0, 170.0, 42.0, 48.0, 48.0, 84.0, 116.0, 116.0, 210.0, 64.0];
        let heads = [
            ("", tr("Ticked: its new time is applied", "Отмечено: новое время применится")),
            (tr("Trip", "Рейс"), tr("Click one to see it stop by stop", "Щёлкните, чтобы увидеть по остановкам")),
            (tr("Stops", "Ост."), ""),
            (tr("km", "км"), ""),
            (names()[0], tr("The time in the map (the shortest profile)", "Время на карте (самый короткий профиль)")),
            (names()[1], tr("By the settings above, in whole minutes, and how much that changes", "По настройкам выше, в целых минутах, и на сколько меняется")),
            (names()[2], tr("At your pace, and how early you would be", "В вашем темпе, и насколько раньше вы приедете")),
            (names()[3], tr("At the AI buses' pace, and how late they would be", "В темпе ИИ, и насколько он опоздает")),
            (tr("Timed stop", "Остановка с ожиданием"), tr("Where a bus that is early waits. One is suggested when you would be more than 6 minutes early", "Где ждёт автобус, пришедший раньше. Предлагается, если вы приехали бы раньше более чем на 6 минут")),
            (tr("Buses", "Автобусы"), tr("What the line needs on its busiest day, were its tours linked anew: now » with the new times", "Сколько нужно линии в самый загруженный день, если связать выходы заново: сейчас » с новыми временами")),
        ];
        let h = ui.spacing().interact_size.y;
        let cell = |ui: &mut egui::Ui, w: f32, add: &mut dyn FnMut(&mut egui::Ui)| {
            ui.allocate_ui_with_layout(Vec2::new(w, h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_width(w);
                ui.set_max_width(w);
                add(ui);
            });
        };
        let detail = if self.trying.opened.is_some() { 290.0 } else { 0.0 };
        egui::ScrollArea::horizontal().id_salt("tt trial wide").auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                for (w, (t, hint)) in WIDE.iter().zip(heads) {
                    cell(ui, *w, &mut |ui| {
                        let r = ui.label(RichText::new(t).small().color(pal().text_dim));
                        if !hint.is_empty() {
                            r.on_hover_text(hint);
                        }
                    });
                }
            });
            let high = (ui.available_height() - detail).max(120.0);
            egui::ScrollArea::vertical().id_salt("tt trial rows").max_height(high).auto_shrink([false, true]).show_rows(ui, h, v.rows.len(), |ui, range| {
                for r in &v.rows[range] {
                    let key = lower(&r.trip);
                    ui.horizontal(|ui| {
                        let mut on = !self.trying.off.contains(&key);
                        cell(ui, WIDE[0], &mut |ui| {
                            if ui.checkbox(&mut on, "").changed() {
                                if on { self.trying.off.remove(&key) } else { self.trying.off.insert(key.clone()) };
                            }
                        });
                        let open = self.trying.opened.as_deref() == Some(key.as_str());
                        cell(ui, WIDE[1], &mut |ui| {
                            if ui.add(egui::Button::selectable(open, &r.trip).truncate()).clicked() {
                                self.trying.opened = if open { None } else { Some(key.clone()) };
                            }
                        });
                        let (now, new) = (r.now_total(), r.new_total());
                        for (w, t) in [(2, r.stops.len().to_string()), (3, tenth(r.km)), (4, tenth(now)), (5, format!("{new:.0}  ({:+.1})", new - now))] {
                            cell(ui, WIDE[w], &mut |ui| {
                                ui.label(if w == 5 { RichText::new(&t).color(pal().text_strong) } else { RichText::new(&t) });
                            });
                        }
                        let ai = r.ai.last().copied().unwrap_or(0.0);
                        for (w, t, by, more, less) in [(6, r.new_total() - r.early(), r.early(), tr("early", "раньше"), tr("late", "позже")), (7, ai, r.late(), tr("late", "позже"), tr("early", "раньше"))] {
                            cell(ui, WIDE[w], &mut |ui| {
                                ui.add(egui::Label::new(format!("{}  ({} {})", tenth(t), tenth(by.abs()), if by >= 0.0 { more } else { less })).truncate());
                            });
                        }
                        cell(ui, WIDE[8], &mut |ui| self.wait_choice(ui, tt, r, &key));
                        cell(ui, WIDE[9], &mut |ui| {
                            let Some((l, (a, b))) = v.line.get(&key).and_then(|l| Some((l, v.buses.get(l)?))) else {
                                ui.label(RichText::new("–").color(pal().text_dim)).on_hover_text(tr("No tour drives it", "По нему не ездит ни один выход"));
                                return;
                            };
                            let days = [tr("Mon", "Пн"), tr("Tue", "Вт"), tr("Wed", "Ср"), tr("Thu", "Чт"), tr("Fri", "Пт"), tr("Sat", "Сб"), tr("Sun", "Вс")];
                            let all: Vec<String> = (0..7).map(|d| format!("{}: {} » {}", days[d], a[d], b[d])).collect();
                            ui.label(format!("{} » {}", most(a), most(b))).on_hover_text(format!("{}\n{}", l.trim(), all.join("\n")));
                        });
                    });
                }
            });
        });
        if let Some(r) = self.trying.opened.as_ref().and_then(|t| v.rows.iter().find(|r| &lower(&r.trip) == t)) {
            ui.separator();
            self.trial_trip(ui, tt, r);
        }
    }

    /// The stop a bus waits at: the one suggested, another, or none.
    fn wait_choice(&mut self, ui: &mut egui::Ui, tt: &Timetable, r: &Row, key: &str) {
        if r.waits_already {
            ui.label(RichText::new(tr("has one already", "уже есть")).color(pal().text_dim));
            return;
        }
        let none = tr("none", "нет");
        let name = |k: Option<usize>| k.map_or(none.to_string(), |k| format!("{}. {}", k + 1, self.stop_name(tt, r.stops[k]).trim()));
        let mut to = r.wait;
        egui::ComboBox::from_id_salt(("tt trial wait", key)).selected_text(name(r.wait)).width(190.0).truncate().show_ui(ui, |ui| {
            ui.selectable_value(&mut to, None, none);
            for k in (1..r.stops.len().saturating_sub(1)).filter(|k| r.calls[*k]) {
                let text = if r.suggested == Some(k) { format!("{} ({})", name(Some(k)), tr("suggested", "предлагается")) } else { name(Some(k)) };
                ui.selectable_value(&mut to, Some(k), text);
            }
        });
        if to != r.wait {
            if to == r.suggested { self.trying.waits.remove(key) } else { self.trying.waits.insert(key.to_string(), to) };
        }
    }

    /// One trip stop by stop, the four times in a list and drawn.
    fn trial_trip(&self, ui: &mut egui::Ui, tt: &Timetable, r: &Row) {
        let times = [r.now.clone(), r.written(), r.you.clone(), r.ai.clone()];
        let (names, colours) = (names(), colours());
        ui.horizontal(|ui| {
            ui.label(RichText::new(&r.trip).strong());
            ui.label(RichText::new(tr("minutes after the start, leaving each stop", "минуты от начала, отправление с остановки")).small().color(pal().text_dim));
        });
        ui.horizontal_top(|ui| {
            ui.allocate_ui(Vec2::new(470.0, 240.0), |ui| {
                egui::ScrollArea::vertical().id_salt("tt trial stops").auto_shrink([true, false]).show(ui, |ui| {
                    egui::Grid::new("tt trial stop grid").num_columns(5).striped(true).spacing(Vec2::new(12.0, 2.0)).show(ui, |ui| {
                        ui.label("");
                        names.iter().for_each(|n| { ui.label(RichText::new(*n).small().color(pal().text_dim)); });
                        ui.end_row();
                        for (k, id) in r.stops.iter().enumerate() {
                            let mut text = format!("{:>2}. {}", k + 1, self.stop_name(tt, *id).trim());
                            if r.wait == Some(k) {
                                text += &format!(" ({})", tr("waits here", "ждёт здесь"));
                            }
                            ui.allocate_ui_with_layout(Vec2::new(230.0, 16.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.set_min_width(230.0);
                                ui.add(egui::Label::new(text).truncate());
                            });
                            for t in &times {
                                ui.label(t.get(k).map_or(String::new(), |m| format!("{m:.2}")));
                            }
                            ui.end_row();
                        }
                    });
                });
            });
            self.trial_graph(ui, tt, r, &times, &names, &colours);
        });
    }

    fn trial_graph(&self, ui: &mut egui::Ui, tt: &Timetable, r: &Row, times: &[Vec<f64>; 4], names: &[&str; 4], colours: &[Color32; 4]) {
        let n = r.stops.len();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width().clamp(260.0, 520.0), 240.0), egui::Sense::hover());
        let p = ui.painter_at(rect);
        let font = egui::FontId::proportional(10.5);
        // the legend, each name beside a piece of its line
        let mut x = rect.left() + 30.0;
        for (name, c) in names.iter().zip(colours) {
            p.line_segment([egui::pos2(x, rect.top() + 8.0), egui::pos2(x + 14.0, rect.top() + 8.0)], egui::Stroke::new(2.0, *c));
            x = p.text(egui::pos2(x + 18.0, rect.top() + 8.0), egui::Align2::LEFT_CENTER, name, font.clone(), pal().text).right() + 14.0;
        }
        let plot = egui::Rect::from_min_max(rect.min + Vec2::new(30.0, 20.0), rect.max - Vec2::new(44.0, 18.0));
        let top = times.iter().flatten().copied().fold(1.0, f64::max);
        let step = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0].into_iter().find(|s| top / s <= 6.0).unwrap_or(100.0);
        let y = |m: f64| plot.bottom() - (m / top) as f32 * plot.height();
        let x = |k: usize| plot.left() + k as f32 / (n - 1).max(1) as f32 * plot.width();
        let mut m = 0.0;
        while m <= top {
            p.line_segment([egui::pos2(plot.left(), y(m)), egui::pos2(plot.right(), y(m))], egui::Stroke::new(1.0, pal().separator));
            p.text(egui::pos2(plot.left() - 5.0, y(m)), egui::Align2::RIGHT_CENTER, format!("{m:.0}"), font.clone(), pal().text_dim);
            m += step;
        }
        p.text(egui::pos2(plot.center().x, rect.bottom() - 6.0), egui::Align2::CENTER_CENTER, format!("{} 1 – {n}", tr("stops", "остановки")), font.clone(), pal().text_dim);
        for (t, c) in times.iter().zip(colours) {
            p.add(egui::Shape::line(t.iter().enumerate().map(|(k, m)| egui::pos2(x(k), y(*m))).collect(), egui::Stroke::new(2.0, *c)));
        }
        // the ends named, kept apart
        let mut ends: Vec<(f32, usize)> = (0..4).map(|i| (y(times[i].last().copied().unwrap_or(0.0)), i)).collect();
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        for k in 1..4 {
            ends[k].0 = ends[k].0.max(ends[k - 1].0 + 11.0);
        }
        for (at, i) in ends {
            p.text(egui::pos2(plot.right() + 5.0, at), egui::Align2::LEFT_CENTER, names[i], font.clone(), pal().text);
        }
        if let Some(at) = resp.hover_pos().filter(|q| plot.expand(6.0).contains(*q)) {
            let k = (((at.x - plot.left()) / plot.width()).clamp(0.0, 1.0) * (n - 1) as f32).round() as usize;
            p.line_segment([egui::pos2(x(k), plot.top()), egui::pos2(x(k), plot.bottom())], egui::Stroke::new(1.0, pal().text_dim));
            let mut text = format!("{}. {}", k + 1, self.stop_name(tt, r.stops[k]).trim());
            for (t, name) in times.iter().zip(names) {
                text += &format!("\n{name}: {:.2}", t[k]);
            }
            resp.on_hover_text_at_pointer(text);
        }
    }

    /// The times of the trips ticked written into the map, one step to undo.
    fn apply_trial(&mut self, ed: &mut Editor) {
        let (Some((_, view)), Some(doc)) = (self.trying.view.take(), ed.doc.as_mut()) else { return };
        let before = doc.timetable.clone();
        let rows: Vec<&Row> = view.rows.iter().filter(|r| !self.trying.off.contains(&lower(&r.trip))).collect();
        let n = retime::apply(&mut doc.timetable, &rows);
        if n > 0 {
            ed.history.push_snapshot(tr("New trip times", "Новые времена рейсов"), crate::history::Snapshot { timetable: Some(before), ..Default::default() });
        }
        // (the ways are the same: only times changed)
        self.trying.made = ed.doc.as_ref().map(|d| self.made_for(d));
        let same = rows.len() - n;
        let mut said = format!("{} {n}", tr("Trips changed:", "Изменено рейсов:"));
        if same > 0 {
            said += &format!(", {} {same}", tr("already so:", "уже так:"));
        }
        self.trying.said = Some(said);
    }

    /// The table for the scheduling software.
    fn trial_csv(&self, tt: &Timetable, v: &View) -> String {
        let f = retime::field;
        let mut out = String::from("\u{feff}trip,line,stops,km,now,new,you,you early,ai,ai late,timed stop,buses now,buses new,use,note\r\n");
        for r in &v.rows {
            let key = lower(&r.trip);
            let (line, buses) = v.line.get(&key).and_then(|l| Some((l.trim(), v.buses.get(l)?))).map_or((String::new(), [String::new(), String::new()]), |(l, b)| (l.to_string(), [most(&b.0).to_string(), most(&b.1).to_string()]));
            let wait = r.wait.map(|k| self.stop_name(tt, r.stops[k])).unwrap_or_default();
            let on = if self.trying.off.contains(&key) { "0" } else { "1" };
            let note = if r.ai_over() { "AI takes longer than now" } else { "" };
            out += &format!("{},{},{},{:.2},{:.2},{:.0},{:.2},{:.2},{:.2},{:.2},{},{},{},{on},{note}\r\n", f(&r.trip), f(&line), r.stops.len(), r.km, r.now_total(), r.new_total(), r.new_total() - r.early(), r.early(), r.new_total() + r.late(), r.late(), f(&wait), buses[0], buses[1]);
        }
        for (t, l) in &v.left {
            out += &format!("{},,,,,,,,,,,,,0,left out: {}\r\n", f(t), match l { Left::NoStops => "fewer than two stops", Left::NoWay => "no way drawn", Left::Broken => "broken way" });
        }
        out
    }
}
