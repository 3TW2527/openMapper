//! A trip's way picked by hand (#122, #71): the paths clicked in the view one after the
//! other as in OMSI 2's editor, before the first stop and after the last as well, and where
//! two paths of the way do not join (the game's bus loses its way there).

use super::*;
use crate::timetable::way;
use crate::theme::pal;

/// How near the cursor must be to the middle of a path to pick it (m).
const PATH_REACH: f64 = 4.0;

const SELECTED: [f32; 4] = [1.0, 0.55, 0.1, 1.0];
const UNDER: [f32; 4] = [1.0, 1.0, 1.0, 0.95];
const NEW: [f32; 4] = [0.35, 0.95, 0.4, 0.95];
const GONE: [f32; 4] = [1.0, 0.25, 0.2, 0.9];

/// Where the next path clicked goes into the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum After {
    /// Before its first path.
    Start,
    /// After this one of it.
    Path(usize),
}

/// The path under the cursor while paths are clicked, and what a click on it does to the way.
#[derive(Default)]
pub(super) struct Under {
    /// The paths there, the one meant first.
    pub lanes: Vec<usize>,
    /// The way as it would be, for (path, the way it is made from, where, keeping the rest).
    preview: Option<((usize, Vec<usize>, Option<After>, bool), way::Edited)>,
}

/// The lanes of the trip's saved track (None: it has none, or a path of it is not on the map).
pub(super) fn saved_lanes(net: &Network, doc: &Document, name: &str) -> Option<Vec<usize>> {
    let track = doc.timetable.track(name)?;
    way::lanes_of_track(net, &track.entries, &doc.order).into_iter().collect()
}

/// The way of a trip along `lanes`, its stops found on it, kept as the trip's (picked by
/// hand): its track, and the station links where every stop lies on it.
pub(super) fn keep_by_hand(net: &Network, files: &mut Files, doc: &mut Document, name: &str, lanes: &[usize]) -> Route {
    let stations = doc.timetable.trip(name).map(|t| t.stations.clone()).unwrap_or_default();
    let pos: Vec<Option<DVec3>> = stations.iter().map(|id| timetable::stop_world(doc, files, *id)).collect();
    let r = way::along(net, lanes, &pos, doc.global.left_hand_traffic);
    let links = if r.stops.len() == stations.len() && stations.len() >= 2 { r.links(net, &doc.order, &stations) } else { Vec::new() };
    doc.timetable.set_by_hand(name, Some((r.track(net, &doc.order), links, r.placed())));
    r
}

/// A path as the lists and the cursor name it.
pub(super) fn path_name(net: &Network, l: usize) -> String {
    let lane = &net.lanes[l];
    let what = if lane.spline { tr("spline", "сплайн") } else { tr("object", "объект") };
    format!("{} {} · {} {} · {:.0} m", what, lane.key.id, tr("path", "путь"), lane.key.path, lane.length())
}

impl TimetableUi {
    /// The lanes the trip drives now: picked by hand, else as found.
    fn way_lanes(&self, doc: &Document, name: &str) -> Vec<usize> {
        let Some(net) = &self.net else { return Vec::new() };
        if doc.timetable.by_hand(name) {
            return saved_lanes(net, doc, name).unwrap_or_default();
        }
        // (a way found only part of the way: picking goes on from where it stops)
        self.shown.as_ref().filter(|s| s.0.eq_ignore_ascii_case(name)).map(|s| s.3.lanes.clone()).unwrap_or_default()
    }

    /// The trip's way set to `lanes`, picked by hand from now on.
    pub(super) fn set_way(&mut self, doc: &mut Document, name: &str, lanes: &[usize]) {
        if self.hold_way(&doc.timetable, name, lanes) {
            return;
        }
        let Some(net) = &self.net else { return };
        let was = doc.timetable.track(name).map(|t| t.entries.clone());
        let r = keep_by_hand(net, &mut self.files, doc, name, lanes);
        if r.problems.is_empty() {
            self.problems.remove(&lower(name));
        } else {
            self.problems.insert(lower(name), r.problems);
        }
        self.routed.remove(&lower(name));
        self.shown = None;
        self.others_follow(doc, name, was);
    }

    /// What the trip shown drives on.
    pub(super) fn ways_shown(&self, name: &str) -> Ways {
        self.ways.get(&lower(name)).copied().or_else(|| self.shown.as_ref().filter(|s| s.0 == name).and_then(|s| s.3.ways)).unwrap_or(Ways::Road)
    }

    /// The paths under the cursor (as it stands over the view now), the one meant first.
    pub(super) fn lanes_here(&self, ed: &Editor, name: &str) -> Vec<usize> {
        let Some(net) = &self.net else { return Vec::new() };
        // (no ray yet: straight down on the point)
        let Some(ray) = ed.aim.or_else(|| ed.cursor.map(|c| (c + DVec3::Z * 200.0, -DVec3::Z))) else { return Vec::new() };
        way::lanes_under(net, ray, PATH_REACH, self.ways_shown(name))
    }

    /// Once a frame while paths are clicked: the one under the cursor, and the way a click on it
    /// would make.
    pub(super) fn hover_path(&mut self, ed: &Editor) {
        let on = (self.way_edit || self.via_edit.is_some()) && ed.cursor_in_view && self.ask.is_none();
        let (Some(name), Some(doc), true) = (self.trip.clone(), ed.doc.as_ref(), on) else {
            self.under = Under::default();
            return;
        };
        self.under.lanes = self.lanes_here(ed, &name);
        let first = self.under.lanes.first().copied();
        let (Some(l), true) = (first, self.way_edit) else {
            self.under.preview = None;
            return;
        };
        let lanes = self.way_lanes(doc, &name);
        if lanes.contains(&l) {
            self.under.preview = None;
            return;
        }
        let key = (l, lanes, self.way_at, self.way_keep);
        if self.under.preview.as_ref().is_some_and(|p| p.0 == key) {
            return;
        }
        self.under.preview = self.edited(&key.1, l).map(|e| (key, e));
    }

    /// The way `lanes` with the path `l` clicked put in where the edits go on (None: no path of
    /// the way is chosen yet).
    fn edited(&self, lanes: &[usize], l: usize) -> Option<way::Edited> {
        let net = self.net.as_ref()?;
        if lanes.is_empty() {
            return Some(way::Edited { lanes: vec![l], at: 0 });
        }
        match self.way_at? {
            After::Start => Some(way::begin_at(net, lanes, l)),
            After::Path(at) if at < lanes.len() => {
                // (up to the next stop another way may take the place of the old one)
                let next = self.shown.as_ref().filter(|s| s.3.lanes == lanes).and_then(|s| s.3.stops.iter().map(|x| x.0).find(|k| *k > at));
                Some(way::go_on(net, lanes, at, l, next, self.way_keep))
            }
            After::Path(_) => None,
        }
    }

    /// While the paths are edited: a click on a path of the way chooses it, the edits go on after
    /// it; a click on another path leads the way over it from there (see [`way::go_on`]).
    pub(super) fn click_path(&mut self, ed: &mut Editor) {
        if ed.picked.take().is_none() {
            return;
        }
        let Some(name) = self.trip.clone() else { return };
        let there = self.lanes_here(ed, &name);
        let Some(doc) = ed.doc.as_mut() else { return };
        let Some(&l) = there.first() else {
            ed.toasts.push(crate::editor::Toast { text: tr("No path there: click a lane of a road (View > AI lanes shows them)", "Здесь нет пути: кликните по полосе дороги (Вид > Полосы ИИ показывает их)").into(), at: std::time::Instant::now(), error: true });
            return;
        };
        let lanes = self.way_lanes(doc, &name);
        self.others = None;
        if let Some(k) = self.next_on_way(&lanes, l) {
            self.way_at = Some(After::Path(k));
            self.way_seen = lanes.clone();
            self.way_reveal = true;
            // (branches of a junction that lie on each other: another one may have been meant)
            if there.len() > 1 {
                self.others = Some((lanes, Some(After::Path(k.saturating_sub(1))), there));
            }
            return;
        }
        let was = self.way_at;
        if !self.put_path(doc, &name, &lanes, l) {
            ed.toasts.push(crate::editor::Toast { text: tr("First click the path of the way (blue) after which it is to change", "Сначала щёлкните путь маршрута (синий), после которого он должен измениться").into(), at: std::time::Instant::now(), error: true });
            return;
        }
        if there.len() > 1 {
            self.others = Some((lanes, was, there));
        }
    }

    /// Where the way drives lane `l`: the first place after the one chosen, else the first.
    fn next_on_way(&self, lanes: &[usize], l: usize) -> Option<usize> {
        let at = |from: usize| (from..lanes.len()).find(|&k| lanes[k] == l);
        match self.way_at {
            Some(After::Path(k)) => at(k + 1).or_else(|| at(0)),
            _ => at(0),
        }
    }

    /// The path `l` put into the way `lanes` where the edits go on; the next go on after it.
    /// False: no path of the way is chosen.
    fn put_path(&mut self, doc: &mut Document, name: &str, lanes: &[usize], l: usize) -> bool {
        let Some(e) = self.edited(lanes, l) else { return false };
        let Some(net) = &self.net else { return false };
        let long = |v: &[usize]| match v.last() {
            Some(&x) => way::metres(net, v, 0.0, net.lanes[x].length()),
            None => 0.0,
        };
        let (was, now) = (long(lanes), long(&e.lanes));
        self.set_way(doc, name, &e.lanes);
        self.way_seen = e.lanes.clone();
        self.way_change = Some((was, now));
        if self.way_at != Some(After::Start) {
            self.way_at = Some(After::Path(e.at));
        }
        self.way_reveal = true;
        true
    }

    /// The path edited after, the one under the cursor and what a click there would change, drawn
    /// in the view.
    pub(super) fn overlay_paths(&self, doc: &Document, net: &Network, cam: &crate::camera::Camera, w: f32, x: &mut FrameExtras) {
        let mut draw = |l: usize, wide: f32, c: [f32; 4], lift: f64| {
            let Some(lane) = net.lanes.get(l) else { return };
            let up = DVec3::Z * lift;
            for s in lane.pts.windows(2) {
                crate::editor::line(&mut x.overlay, cam, s[0] + up, s[1] + up, w * wide, c);
            }
            // (which way it is driven)
            let (n, len) = (lane.pts.len(), lane.length());
            if n >= 2 && len > 1.0 {
                let tip = lane.point_at(len * 0.6) + up;
                let back = lane.point_at((len * 0.6 - (w as f64 * 5.0).min(len * 0.4)).max(0.0)) + up;
                let side = (tip - back).cross(DVec3::Z).normalize_or_zero() * (w as f64 * 3.0);
                crate::editor::line(&mut x.overlay, cam, back + side, tip, w * wide, c);
                crate::editor::line(&mut x.overlay, cam, back - side, tip, w * wide, c);
            }
        };
        let Some(name) = &self.trip else { return };
        if self.way_edit {
            let lanes = self.way_lanes(doc, name);
            if let Some((_, e)) = &self.under.preview {
                let (old, new): (std::collections::HashSet<usize>, std::collections::HashSet<usize>) = (lanes.iter().copied().collect(), e.lanes.iter().copied().collect());
                old.difference(&new).for_each(|&l| draw(l, 1.6, GONE, 0.5));
                new.difference(&old).for_each(|&l| draw(l, 1.6, NEW, 0.55));
            }
            if let Some(After::Path(k)) = self.way_at {
                if let Some(&l) = lanes.get(k) {
                    draw(l, 2.4, SELECTED, 0.6);
                }
            }
        }
        if let Some(&l) = self.under.lanes.first() {
            draw(l, 1.8, UNDER, 0.65);
        }
    }

    /// Beside the cursor: which path is under it.
    pub(super) fn path_tip(&self, ctx: &egui::Context, ed: &Editor) {
        let (Some(net), Some(&l), Some(doc), Some(name)) = (&self.net, self.under.lanes.first(), ed.doc.as_ref(), &self.trip) else { return };
        let Some(at) = ctx.pointer_hover_pos() else { return };
        let lane = &net.lanes[l];
        let mut text = path_name(net, l);
        if self.way_edit {
            match self.next_on_way(&self.way_lanes(doc, name), l) {
                Some(k) => text += &format!("\n{} {}", tr("On the way, number", "В маршруте, номер"), k + 1),
                None if self.under.preview.is_none() => text += &format!("\n{}", tr("First click a path of the way (blue)", "Сначала щёлкните путь маршрута (синий)")),
                None => text += &format!("\n{}", tr("Click: the way takes it (green new, red left out)", "Щелчок: маршрут пойдёт по нему (зелёное: новое, красное: убирается)")),
            }
        }
        if lane.against {
            text += &format!("\n{}", tr("Against its direction", "Против его направления"));
        }
        egui::Area::new(egui::Id::new("tt path tip")).fixed_pos(at + Vec2::new(18.0, 14.0)).order(egui::Order::Tooltip).interactable(false).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(RichText::new(text).small()));
        });
    }

    /// The trip's paths are edited in the view from now on, or no longer.
    pub(super) fn edit_paths(&mut self, on: bool) {
        self.way_edit = on;
        (self.way_at, self.others, self.way_change) = (None, None, None);
        if on {
            self.want_lanes = true;
            (self.picking, self.via_edit) = (false, None);
        }
    }

    /// The trip's way: found along the roads or picked by hand, its paths, and where it breaks.
    pub(super) fn way_section(&mut self, ui: &mut egui::Ui, doc: &mut Document, name: &str, actions: &mut Vec<Action>) {
        if self.net.is_none() {
            return;
        }
        let hand = doc.timetable.by_hand(name);
        let lanes = self.way_lanes(doc, name);
        let others = doc.timetable.sharers(name);
        if !others.is_empty() {
            ui.add(egui::Label::new(RichText::new(format!("{} {}", tr("Track shared with:", "Общий путь с:"), others.join(", "))).small().color(pal().text_dim)).wrap());
        }
        ui.add_space(4.0);
        let mut again = false;
        ui.horizontal_wrapped(|ui| {
            let label = if self.way_edit { tr("Done with the paths", "Готово") } else { tr("Edit the paths on the map", "Править пути на карте") };
            if ui.add(egui::Button::selectable(self.way_edit, icons::labelled(Icon::Route, label))).on_hover_text(tr("Choose the way yourself, path by path, as in OMSI 2's editor", "Выберите путь сами, путь за путём, как в редакторе OMSI 2")).clicked() {
                self.edit_paths(!self.way_edit);
            }
            if hand && ui.button(icons::labelled(Icon::Route, tr("Find the way automatically", "Найти путь автоматически"))).on_hover_text(tr("Forget the paths picked: the way is found along the roads again", "Забыть выбранные пути: путь снова найдётся по дорогам")).clicked() {
                doc.timetable.set_by_hand(name, None);
                again = true;
            }
        });
        if again {
            self.edit_paths(false);
            self.shown = None;
        }

        if hand {
            ui.label(RichText::new(tr("The paths were picked by hand: they are kept when the stops change.", "Пути выбраны вручную: они сохраняются при изменении остановок.")).small().color(pal().text_dim));
        }
        if self.way_edit {
            self.edit_section(ui, doc, name, &lanes);
        }
        let Some(net) = &self.net else { return };
        // where the way breaks
        let gaps = way::gaps(net, &lanes);
        for &(k, m) in &gaps {
            ui.horizontal_wrapped(|ui| {
                let text = format!("{} {} ({:.1} m): {}", tr("The way breaks after path", "Путь прерывается после пути"), k + 1, m, tr("the paths do not join, the bus's GPS loses its way here in the game", "пути не соединены, GPS автобуса в игре здесь теряет маршрут"));
                ui.label(coloured(icons::labelled(Icon::Warning, &text), pal().warn));
                if small_button(ui, Icon::Focus, tr("Show on the map", "Показать на карте")) {
                    actions.push(Action::LookAt(net.lanes[lanes[k]].pts.last().unwrap().truncate()));
                }
            });
        }
        // (a trip from another program is only mended when asked to)
        if doc.timetable.authored(name) {
            let gone = doc.timetable.track(name).map(|t| way::lanes_of_track(net, &t.entries, &doc.order).iter().filter(|l| l.is_none()).count()).unwrap_or(0);
            if gone > 0 {
                ui.label(coloured(icons::labelled(Icon::Warning, &format!("{} {gone}", tr("Paths of its track that are not on the map:", "Путей его маршрута нет на карте:"))), pal().warn));
            }
            if (gone > 0 || !gaps.is_empty()) && ui.button(icons::labelled(Icon::Route, tr("Mend the way", "Починить путь"))).on_hover_text(tr("Finds the way anew only between the stops where it breaks; the rest stays", "Находит путь заново только между остановками, где он прерывается; остальное не меняется")).clicked() {
                doc.timetable.mend_way(name);
                self.shown = None;
            }
        }
        if lanes.is_empty() {
            return;
        }
        let mut remove: Option<Vec<usize>> = None;
        let mut choose = None;
        let shown = self.shown.as_ref().filter(|s| s.0 == name).map(|s| s.3.clone());
        egui::CollapsingHeader::new(icons::labelled(Icon::Route, &format!("{} ({})", tr("Paths of the way", "Пути маршрута"), lanes.len()))).id_salt(("tt way paths", lower(name), self.way_edit)).default_open(self.way_edit).show(ui, |ui| {
            // (where the stops are, to trim the way before the first and after the last)
            let stop_at: Vec<usize> = shown.as_ref().filter(|r| r.lanes == lanes).map(|r| r.stops.iter().map(|s| s.0).collect()).unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                if let (Some(&a), Some(&b)) = (stop_at.first(), stop_at.last()) {
                    if ui.add_enabled(a > 0, egui::Button::new(icons::labelled(Icon::Cut, tr("Cut before the first stop", "Убрать до первой остановки")))).clicked() {
                        remove = Some(lanes[a..].to_vec());
                    }
                    if ui.add_enabled(b + 1 < lanes.len(), egui::Button::new(icons::labelled(Icon::Cut, tr("Cut after the last stop", "Убрать после последней остановки")))).clicked() {
                        remove = Some(lanes[..=b].to_vec());
                    }
                }
            });
            let chosen = if let (true, Some(After::Path(k))) = (self.way_edit, self.way_at) { Some(k) } else { None };
            let row = ui.spacing().interact_size.y;
            let mut area = egui::ScrollArea::vertical().id_salt(("tt way list", lower(name))).max_height(360.0).auto_shrink([false, true]);
            if let (Some(k), true) = (chosen, self.way_reveal) {
                area = area.vertical_scroll_offset(((k as f32 - 4.0) * (row + ui.spacing().item_spacing.y)).max(0.0));
            }
            area.show_rows(ui, row, lanes.len(), |ui, range| {
                for k in range {
                    let l = lanes[k];
                    let lane = &net.lanes[l];
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if small_button(ui, Icon::Delete, tr("Take out", "Убрать")) {
                                let mut v = lanes.clone();
                                v.remove(k);
                                remove = Some(v);
                            }
                            if small_button(ui, Icon::Focus, tr("Show on the map", "Показать на карте")) {
                                actions.push(Action::LookAt(lane.point_at(lane.length() * 0.5).truncate()));
                            }
                            if stop_at.contains(&k) {
                                ui.label(Icon::Bus.text(14.0).color(pal().accent)).on_hover_text(tr("A stop on this path", "Остановка на этом пути"));
                            }
                            let broken = gaps.iter().any(|g| g.0 == k);
                            let text = RichText::new(format!("{:>3}. {}", k + 1, path_name(net, l))).color(if broken { pal().warn } else { pal().text });
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                if ui.add(egui::Button::selectable(chosen == Some(k), text).truncate()).on_hover_text(tr("Edit the way after this path", "Править маршрут после этого пути")).clicked() {
                                    choose = Some(k);
                                }
                            });
                        });
                    });
                }
            });
        });
        self.way_reveal = false;
        if let Some(k) = choose {
            if !self.way_edit {
                self.edit_paths(true);
            }
            (self.way_at, self.others, self.way_seen) = (Some(After::Path(k)), None, lanes.clone());
        }
        if let Some(v) = remove {
            self.set_way(doc, name, &v);
            // (what the edits went on after may be another path now)
            (self.way_at, self.others, self.way_change) = (None, None, None);
        }
    }

    /// While the paths are edited: where the next click goes, the other paths where the last one
    /// was, and what it did.
    fn edit_section(&mut self, ui: &mut egui::Ui, doc: &mut Document, name: &str, lanes: &[usize]) {
        let Some(net) = &self.net else { return };
        let wrapped = |ui: &mut egui::Ui, t: RichText| ui.add(egui::Label::new(t).wrap());
        // (undone, or changed elsewhere: the edits go on after the same path, if it is still there)
        if self.way_seen != lanes {
            if let Some(After::Path(k)) = self.way_at {
                let same = self.way_seen.get(k).and_then(|l| lanes.iter().position(|x| x == l));
                self.way_at = if self.way_seen.get(k).is_some() && lanes.get(k) == self.way_seen.get(k) { Some(After::Path(k)) } else { same.map(After::Path) };
                self.others = None;
            }
            self.way_seen = lanes.to_vec();
        }
        let (mut at, mut keep, mut other) = (self.way_at, self.way_keep, None);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            match at {
                _ if lanes.is_empty() => {
                    wrapped(ui, RichText::new(tr("Click the first path of the way, then one path after the other.", "Щёлкните первый путь маршрута, затем остальные по порядку.")).color(pal().accent));
                }
                None => {
                    wrapped(ui, RichText::new(tr("1. Click a path of the way (blue). Everything before it stays as it is.", "1. Щёлкните путь маршрута (синий). Всё до него останется как есть.")).color(pal().accent));
                }
                Some(After::Start) => {
                    wrapped(ui, RichText::new(tr("Click where the way is to begin: it leads from there to its first path.", "Щёлкните, где маршрут должен начинаться: оттуда он дойдёт до своего первого пути.")).color(pal().accent));
                }
                Some(After::Path(k)) => {
                    wrapped(ui, RichText::new(format!("{} {}: {}", tr("Editing after path", "Правка после пути"), k + 1, path_name(net, lanes[k]))).strong().color(pal().text_strong));
                    wrapped(ui, RichText::new(tr("2. Click the lane the bus is to take next. Click on from there, or click another blue path to edit after that one.", "2. Щёлкните полосу, по которой автобус поедет дальше. Продолжайте оттуда или щёлкните другой синий путь, чтобы править после него.")).small().color(pal().accent));
                    crate::ui::check(ui, &mut keep, tr("Keep detours after it", "Сохранять крюки после него")).on_hover_text(tr("On: the bus goes back to the old way as soon as it can. Off: a much shorter way on to the next stop takes the place of the old one", "Включено: автобус вернётся на прежний маршрут как можно раньше. Выключено: гораздо более короткий путь до следующей остановки заменит прежний"));
                }
            }
            ui.horizontal_wrapped(|ui| {
                if !lanes.is_empty() && at != Some(After::Start) && ui.button(tr("Before the start", "Перед началом")).on_hover_text(tr("Lead the way to its first path from further back", "Начать маршрут раньше его первого пути")).clicked() {
                    at = Some(After::Start);
                }
                if at.is_some() && !lanes.is_empty() && ui.button(tr("Choose another path", "Выбрать другой путь")).clicked() {
                    at = None;
                }
            });
            if let Some((was, now)) = self.way_change {
                let d = now - was;
                let text = if d.abs() < 1.0 { tr("The way is as long as before.", "Длина маршрута не изменилась.").to_string() } else { format!("{} {:.0} m {}. Ctrl+Z: {}", tr("The way is now", "Маршрут стал на"), d.abs(), if d > 0.0 { tr("longer", "длиннее") } else { tr("shorter", "короче") }, tr("undo", "отменить")) };
                wrapped(ui, RichText::new(text).small().color(pal().text_dim));
            }
            if let Some((_, _, there)) = &self.others {
                wrapped(ui, RichText::new(tr("Several paths lie there. Another one was meant?", "Здесь лежит несколько путей. Имелся в виду другой?")).small().color(pal().text_dim));
                for (i, &l) in there.iter().enumerate().filter(|(_, l)| **l < net.lanes.len()) {
                    if ui.add(egui::Button::selectable(i == 0, path_name(net, l)).truncate()).clicked() && i > 0 {
                        other = Some(i);
                    }
                }
            }
        });
        if at != self.way_at {
            (self.way_at, self.others) = (at, None);
        }
        self.way_keep = keep;
        // (the other path in place of the one taken: from the way as it was before the click)
        if let (Some(i), Some((was, from, mut there))) = (other, self.others.take()) {
            there.swap(0, i);
            self.way_at = from;
            if let Some(k) = was.iter().position(|x| *x == there[0]) {
                self.set_way(doc, name, &was);
                self.way_at = Some(After::Path(k));
            } else {
                self.put_path(doc, name, &was, there[0]);
            }
            self.others = Some((was, from, there));
        }
    }
}
