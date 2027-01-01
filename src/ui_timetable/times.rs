//! A trip's time profiles (#116): the trip's time and the time from stop to stop of each,
//! and how each stop is served (#71: OMSI 2's five ways).

use super::*;
use crate::timetable::profile;
use crate::theme::pal;

/// A profile for a trip that has none (OMSI's editor names it so).
fn standard(minutes: f32) -> omsi_timetable::TripProfile {
    omsi_timetable::TripProfile { name: "standard".into(), factor: minutes, ..Default::default() }
}

/// The pace and the time at a stop, for the trip's estimate and the trial of many.
pub(super) fn driving_fields(ui: &mut egui::Ui, d: &mut crate::timetable::estimate::Driving) {
    ui.label(tr("Pace", "Темп")).on_hover_text(tr("The time between the stops against the one reckoned from limits, bends and lights: 0.76 is 76 %", "Время между остановками относительно рассчитанного по ограничениям, поворотам и светофорам: 0.76 это 76 %"));
    ui.add(egui::DragValue::new(&mut d.pace).range(0.3..=2.0).speed(0.01).fixed_decimals(2));
    ui.label(tr("At a stop", "На остановке"));
    ui.add(egui::DragValue::new(&mut d.stop).range(0.0..=300.0).speed(0.5).max_decimals(1).suffix(tr(" s", " с")));
    ui.label(tr("Each rider", "На пассажира")).on_hover_text(tr("How much longer the bus stands for each who boards", "Насколько дольше автобус стоит из-за каждого входящего"));
    ui.add(egui::DragValue::new(&mut d.board).range(0.0..=60.0).speed(0.1).max_decimals(1).suffix(tr(" s", " с")));
    ui.label(tr("Riders a stop", "Пассажиров на остановке")).on_hover_text(tr("How many board at each stop", "Сколько человек входит на каждой остановке"));
    ui.add(egui::DragValue::new(&mut d.riders).range(0.0..=100.0).speed(0.1).max_decimals(1));
}

impl TimetableUi {
    /// How times are reckoned (the user's settings, once they are read).
    pub(super) fn trial(&self) -> crate::timetable::retime::Trial {
        self.trial.unwrap_or_default()
    }

    /// The trip's profiles, the one shown with its time from stop to stop (`legs`: the metres
    /// between the stops; `route`: the way, to reckon the time from).
    pub(super) fn times_section(&mut self, ui: &mut egui::Ui, tt: &mut Timetable, name: &str, stations: &[i64], legs: &[f64], route: Option<&Route>) {
        let Some(t) = tt.trip(name).cloned() else { return };
        let n = stations.len();
        let count = t.profiles.len().max(1);
        if self.profile >= count {
            self.profile = 0;
        }
        let pi = self.profile;
        let mut p = t.profiles.get(pi).cloned().unwrap_or_else(|| standard(10.0));
        if !(p.factor > 0.0) {
            p.factor = 10.0;
        }
        let before = p.clone();
        let mut add = false;
        let mut remove = false;
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Time profile", "Профиль времени")).on_hover_text(tr("A trip can have several profiles (rush hour, night…): each tour's departure says which one it runs to", "У рейса может быть несколько профилей (час пик, ночь…): каждое отправление выхода указывает, по какому оно идёт"));
            egui::ComboBox::from_id_salt(("tt profile", lower(name))).selected_text(format!("{} · {}", p.name.trim(), mmss(p.factor))).width(170.0).show_ui(ui, |ui| {
                for (k, x) in t.profiles.iter().enumerate() {
                    if ui.selectable_label(k == pi, format!("{} · {}", x.name.trim(), mmss(x.factor))).clicked() {
                        self.profile = k;
                    }
                }
            });
            ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(90.0)).on_hover_text(tr("The profile's name", "Имя профиля"));
            if small_button(ui, Icon::Copy, tr("A new profile, a copy of this one", "Новый профиль, копия этого")) {
                add = true;
            }
            if count > 1 && small_button(ui, Icon::Delete, tr("Delete this profile (its departures run to the first)", "Удалить этот профиль (его отправления пойдут по первому)")) {
                remove = true;
            }
        });
        // the trip's time
        ui.horizontal(|ui| {
            ui.label(tr("Trip time", "Время в пути"));
            let mut m = p.factor;
            if ui.add(egui::DragValue::new(&mut m).range(0.5..=600.0).speed(0.25).max_decimals(2).suffix(tr(" min", " мин"))).changed() {
                profile::set_total(&mut p, n, m);
            }
        });
        let calls = crate::timetable::estimate::calls(n, &p);
        if let Some((e, stops)) = self.estimate_rows(ui, &calls, count > 1, route) {
            let mut all = t.profiles.clone();
            if all.is_empty() {
                all.push(p.clone());
            }
            all[pi.min(t.profiles.len().saturating_sub(1))] = p;
            crate::timetable::estimate::take(&mut all, &e, stops);
            if let Some(tm) = tt.trip_mut(name) {
                tm.profiles = all;
                tt.touch_trip(name);
            }
            return;
        }
        // from stop to stop
        if n >= 2 {
            let times = timetable::stop_times(n, legs, &p);
            let mut set: Option<(usize, Option<f32>)> = None;
            let mut leg: Option<(usize, f32)> = None;
            let mut clear = false;
            egui::CollapsingHeader::new(icons::labelled(Icon::Schedule, tr("Times from stop to stop", "Время от остановки до остановки"))).id_salt(("tt times", lower(name))).default_open(true).show(ui, |ui| {
                ui.label(RichText::new(tr("The time from the stop before can be set at each stop: the times after it move along, the trip's time with them. Times not set follow the distance between the fixed ones; at a fixed stop a bus that is early waits.", "У каждой остановки можно задать время от предыдущей: следующие времена сдвигаются, а с ними и время рейса. Незаданные времена следуют расстоянию между закреплёнными; на закреплённой остановке автобус, пришедший раньше, ждёт.")).small().color(pal().text_dim));
                egui::Grid::new(("tt stop times", lower(name))).num_columns(4).striped(true).spacing(Vec2::new(12.0, 3.0)).show(ui, |ui| {
                    ui.label(RichText::new(tr("Stop", "Остановка")).small().color(pal().text_dim));
                    ui.label(RichText::new(tr("From the stop before", "От предыдущей")).small().color(pal().text_dim));
                    ui.label(RichText::new(tr("After departure", "После отправления")).small().color(pal().text_dim));
                    ui.label("");
                    ui.end_row();
                    for (i, (a, d, fixed)) in times.iter().enumerate() {
                        let label = format!("{:>2}. {}", i + 1, self.stop_name(tt, stations[i]));
                        ui.allocate_ui_with_layout(Vec2::new(220.0, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_min_width(220.0);
                            ui.add(egui::Label::new(label).truncate());
                        });
                        let at = if i + 1 == n { *a } else { *d };
                        if i > 0 {
                            let mut m = *a - times[i - 1].1;
                            if ui.add(egui::DragValue::new(&mut m).range(0.0..=600.0).speed(0.05).max_decimals(2).suffix(tr(" min", " мин"))).on_hover_text(tr("Minutes from the stop before to this one", "Минуты от предыдущей остановки до этой")).changed() {
                                leg = Some((i, m));
                            }
                        } else {
                            ui.label("");
                        }
                        ui.label(RichText::new(format!("+{}", mmss(at))).color(if *fixed { pal().text_strong } else { pal().text_dim }));
                        if i > 0 && i + 1 < n && check(ui, *fixed, tr("fixed", "закреплено")) {
                            set = Some((i, if *fixed { None } else { Some((at * 2.0).round() / 2.0) }));
                        } else if i == 0 || i + 1 == n {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
                if times.iter().skip(1).take(n.saturating_sub(2)).any(|t| t.2) && ui.button(icons::labelled(Icon::Spread, tr("Spread all by distance", "Распределить по расстоянию"))).clicked() {
                    clear = true;
                }
            });
            if clear {
                p.man_arr_time.clear();
                p.man_dep_time.clear();
            }
            if let Some((i, m)) = set {
                timetable::set_stop_time(&mut p, n, i, m);
            }
            if let Some((i, m)) = leg {
                profile::set_leg(&mut p, n, legs, i, m);
            }
        }
        if add {
            if let Some(k) = tt.add_profile(name, pi) {
                self.profile = k;
            }
            return;
        }
        if remove {
            tt.remove_profile(name, pi);
            self.profile = 0;
            return;
        }
        if p.name.trim().is_empty() {
            p.name = before.name.clone();
        }
        if p != before {
            let Some(tm) = tt.trip_mut(name) else { return };
            if tm.profiles.is_empty() {
                tm.profiles.push(standard(10.0));
            }
            if let Some(slot) = tm.profiles.get_mut(pi) {
                *slot = p;
            }
            tt.touch_trip(name);
        }
    }

    /// The time a bus needs for the way, what it is made of, and buttons to take it over: what is
    /// taken, and whether at every stop.
    fn estimate_rows(&mut self, ui: &mut egui::Ui, calls: &[bool], several: bool, route: Option<&Route>) -> Option<(crate::timetable::estimate::Estimate, bool)> {
        use crate::timetable::estimate;
        let mut trial = self.trial();
        let e = self.net.as_ref().zip(route).and_then(|(net, r)| estimate::estimate(net, r, calls, &trial.driving, None))?;
        let min = |s: f64| mmss((s / 60.0) as f32);
        let mut take = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{} {}", tr("Estimated:", "Расчётное:"), min(e.total()))).strong()).on_hover_text(tr("Driven along this trip's own way: by the speed limits, the bends, the stops it calls at and the traffic lights' programs, at the pace set below", "По пути этого рейса: с учётом ограничений скорости, поворотов, остановок и программ светофоров, в темпе, заданном ниже"));
            let ratio = if several { tr("\nThe trip's other profiles change with it, each as much longer as it is now", "\nДругие профили рейса меняются вместе с ним, каждый настолько же длиннее, как сейчас") } else { "" };
            if ui.button(tr("Use for the trip", "Взять для рейса")).on_hover_text(format!("{}{ratio}", tr("Only the trip's time, in whole minutes; times fixed at stops stay", "Только время рейса, в целых минутах; времена, закреплённые на остановках, остаются"))).clicked() {
                take = Some(false);
            }
            if ui.button(tr("Use at every stop", "Взять для каждой остановки")).on_hover_text(format!("{}{ratio}", tr("The trip's time, and the time at each stop as the bus gets there.\nIn openOMSI a bus that is early waits at every stop that has a time of its own: you would wait at each of them. AI buses are slower than these times and do not", "Время рейса и время на каждой остановке по ходу автобуса.\nВ openOMSI автобус, пришедший раньше, ждёт на каждой остановке с собственным временем: вы будете ждать на каждой. Автобусы ИИ медленнее этих времён и не ждут"))).clicked() {
                take = Some(true);
            }
        });
        let parts = format!("{} {} · {} {} ({}) · {} {} · {} {}", tr("driving", "движение"), min(e.drive), tr("lights", "светофоры"), min(e.lights), e.light_count, tr("stops", "остановки"), min(e.stands.iter().sum()), tr("traffic", "помехи"), min(e.traffic));
        ui.label(RichText::new(parts).small().color(pal().text_dim));
        ui.horizontal_wrapped(|ui| {
            let d = &mut trial.driving;
            ui.label(tr("Top speed", "Макс. скорость"));
            ui.add(egui::DragValue::new(&mut d.top).range(20.0..=120.0).speed(1.0).max_decimals(0).suffix(tr(" km/h", " км/ч")));
            ui.label(tr("Traffic", "Помехи")).on_hover_text(tr("What other traffic adds to the driving time", "Насколько другой транспорт удлиняет движение"));
            let mut t = d.traffic * 100.0;
            if ui.add(egui::DragValue::new(&mut t).range(0.0..=200.0).speed(1.0).max_decimals(0).suffix(" %")).changed() {
                d.traffic = t / 100.0;
            }
            driving_fields(ui, d);
        });
        self.trial = Some(trial);
        if self.see_times {
            ui.scroll_to_cursor(Some(egui::Align::Center));
        }
        take.map(|stops| (e, stops))
    }

    /// How the bus serves each stop on this trip (`[profile_otherstopping]`, alike in all its
    /// profiles).
    pub(super) fn serve_section(&mut self, ui: &mut egui::Ui, tt: &mut Timetable, name: &str, stations: &[i64]) {
        let Some(t) = tt.trip(name).cloned() else { return };
        let n = stations.len();
        if n < 2 {
            return;
        }
        let p = t.profiles.get(self.profile).or(t.profiles.first()).cloned().unwrap_or_default();
        let mut serve: Option<(usize, i32)> = None;
        egui::CollapsingHeader::new(icons::labelled(Icon::Bus, tr("How the stops are served", "Как обслуживаются остановки"))).id_salt(("tt serve", lower(name))).default_open(false).show(ui, |ui| {
            ui.label(RichText::new(tr("As in OMSI 2's editor. Hover a choice to see what the bus does.", "Как в редакторе OMSI 2. Наведите на вариант, чтобы увидеть, что делает автобус.")).small().color(pal().text_dim));
            egui::Grid::new(("tt serve grid", lower(name))).num_columns(2).striped(true).spacing(Vec2::new(12.0, 3.0)).show(ui, |ui| {
                for i in 0..n {
                    ui.allocate_ui_with_layout(Vec2::new(220.0, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_min_width(220.0);
                        ui.add(egui::Label::new(format!("{:>2}. {}", i + 1, self.stop_name(tt, stations[i]))).truncate());
                    });
                    let cur = p.other_stopping.iter().find(|x| x.0 == i as i32).map(|x| x.1).unwrap_or(0);
                    let mut v = cur;
                    egui::ComboBox::from_id_salt(("tt serve one", lower(name), i)).selected_text(crate::stops::StopKind::of_serve(cur).unwrap_or("?")).width(250.0).show_ui(ui, |ui| {
                        for k in crate::stops::StopKind::SERVE {
                            ui.selectable_value(&mut v, k, crate::stops::StopKind::of_serve(k).unwrap_or("?")).on_hover_text(crate::stops::StopKind::serve_hint(k));
                        }
                    })
                    .response
                    .on_hover_text(crate::stops::StopKind::serve_hint(cur));
                    if v != cur {
                        serve = Some((i, v));
                    }
                    ui.end_row();
                }
            });
        });
        if let Some((i, v)) = serve {
            let Some(tm) = tt.trip_mut(name) else { return };
            if tm.profiles.is_empty() {
                tm.profiles.push(standard(10.0));
            }
            for p in &mut tm.profiles {
                p.other_stopping.retain(|x| x.0 != i as i32);
                if v != 0 {
                    p.other_stopping.push((i as i32, v));
                }
                p.other_stopping.sort_by_key(|x| x.0);
            }
            tt.touch_trip(name);
        }
    }
}
