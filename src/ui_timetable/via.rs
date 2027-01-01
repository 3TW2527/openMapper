//! The waypoints of a trip, clicked in the view: the bus drives the lane clicked, and the piece
//! between the two stops round it is found anew (see [`crate::timetable::steer`]). What a click
//! makes of the way is shown before it is made, and so is a piece straightened. A way that cannot
//! be driven is not: it is said which path is why.

use super::*;
use crate::timetable::steer::{self, Why};
use crate::timetable::via::{self, Via};

/// The most paths named as the reason at once.
const NAMED: usize = 4;

/// What a click, or straightening a piece, makes of the way.
pub(super) struct Plan {
    pub vias: Vec<Via>,
    pub route: Route,
    /// The piece that changes: after which stop, and its metres before and then.
    pub leg: usize,
    pub was: f64,
    pub now: f64,
    /// A waypoint is taken out.
    pub out: bool,
    /// A way much shorter there that cannot be driven, why, and how much shorter it is.
    pub hint: Option<(Why, f64)>,
}

impl Plan {
    /// The piece is longer or shorter for it.
    fn changes(&self) -> bool {
        (self.was - self.now).abs() >= 1.0
    }
}

/// What the last click did: the waypoints before it and after, the paths that lay there, and the
/// piece's metres before and after.
pub(super) struct Clicked {
    before: Vec<Via>,
    after: Vec<Via>,
    there: Vec<usize>,
    metres: (f64, f64),
}

/// A piece asked to be straightened (`edit`: the timetable's count of changes then).
pub(super) struct Straight {
    edit: u64,
    pub leg: usize,
    pub plan: Result<Plan, Why>,
}

/// Why a way cannot be driven (`less`: it would be so much shorter than the one that can).
pub(super) struct Blocked {
    trip: String,
    why: Why,
    less: Option<f64>,
}

fn metres(was: f64, now: f64) -> String {
    let d = now - was;
    let more = match d {
        d if d.abs() < 1.0 => tr("as long as before", "длина та же").to_string(),
        d => format!("{:.0} m {}", d.abs(), if d > 0.0 { tr("longer", "длиннее") } else { tr("shorter", "короче") }),
    };
    format!("{was:.0} m » {now:.0} m ({more})")
}

/// Why, in a few words.
fn short(net: &Network, why: &Why) -> String {
    let name = |l: usize| format!("{} {}", net.lanes[l].key.id, if net.lanes[l].key.path > 0 { format!("· {} {}", tr("path", "путь"), net.lanes[l].key.path) } else { String::new() }).trim().to_string();
    match why {
        Why::WrongWay(l) => {
            let mut names: Vec<String> = Vec::new();
            for n in l.iter().map(|&l| name(l)) {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
            let more = names.len().saturating_sub(NAMED);
            names.truncate(NAMED);
            let more = if more > 0 { format!(" +{more}") } else { String::new() };
            format!("{} {}{more}", if names.len() == 1 { tr("This piece only runs the other way:", "Этот участок идёт только в другую сторону:") } else { tr("These pieces only run the other way:", "Эти участки идут только в другую сторону:") }, names.join(", "))
        }
        Why::Apart(a, b, m) => format!("{} {} / {} ({m:.1} m)", tr("These two lanes do not join:", "Эти две полосы не соединены:"), name(*a), name(*b)),
        Why::Already => tr("The route already goes over this lane", "Маршрут уже идёт по этой полосе").into(),
        Why::NoRoad => tr("No road leads from the route over this lane and on to the next stop", "Нет дороги от маршрута через эту полосу к следующей остановке").into(),
    }
}

impl TimetableUi {
    /// The trip's way goes through all its stops: a waypoint can lead it between two of them.
    pub(super) fn steered(&self, name: &str) -> bool {
        self.shown.as_ref().is_some_and(|s| s.0.eq_ignore_ascii_case(name) && s.3.ok() && s.3.stops.len() >= 2)
    }

    /// The way of trip `name` were its waypoints `vias`.
    fn way_over(&self, doc: &Document, name: &str, vias: &[Via]) -> Result<Route, Why> {
        let (Some(net), Some(t)) = (&self.net, doc.timetable.trip(name)) else { return Err(Why::NoRoad) };
        let ways = Map::of(doc).ways(&self.ways, net, name);
        let r = via::way_over(net, &doc.timetable, name, &doc.order, &self.stands(&t.stations), doc.global.left_hand_traffic, ways, vias).map_err(|e| e.2)?;
        if r.ok() { Ok(r) } else { Err(Why::NoRoad) }
    }

    /// What is made of the way by the waypoints `to` in place of `from`, the piece after stop
    /// `leg` changing.
    fn plan(&self, doc: &Document, name: &str, from: &[Via], to: Vec<Via>, leg: usize, out: bool) -> Result<Plan, Why> {
        let net = self.net.as_ref().ok_or(Why::NoRoad)?;
        let (old, route) = (self.way_over(doc, name, from)?, self.way_over(doc, name, &to)?);
        // (never one that leaves a stop out or serves it elsewhere)
        let stops = |r: &Route| r.stops.iter().map(|s| s.1.lane).collect::<Vec<_>>();
        if stops(&old) != stops(&route) {
            return Err(Why::NoRoad);
        }
        let (was, now) = (old.legs[leg], route.legs[leg]);
        let there: Vec<Vec<usize>> = via::lanes(net, &to).into_iter().filter(|v| v.0 == leg && !v.1.is_empty()).map(|v| v.1).collect();
        let hint = if out { None } else { steer::hindrance(net, &route.stops[leg].1, &route.stops[leg + 1].1, &there, now) };
        Ok(Plan { vias: to, route, leg, was, now, out, hint })
    }

    /// What a click on path `l` does, the waypoints being `vias`: a waypoint more between the two
    /// stops where it is the least way round, or one taken out.
    pub(super) fn plan_via(&self, doc: &Document, name: &str, l: usize, vias: &[Via]) -> Result<Plan, Why> {
        let (Some(net), Some(t)) = (&self.net, doc.timetable.trip(name)) else { return Err(Why::NoRoad) };
        let path = net.lanes[l].key;
        let mut to = vias.to_vec();
        if let Some(k) = vias.iter().position(|v| v.path == path) {
            let leg = to.remove(k).after;
            return self.plan(doc, name, vias, to, leg, true);
        }
        let r = self.way_over(doc, name, vias)?;
        let led: Vec<(usize, Vec<usize>)> = via::lanes(net, vias).into_iter().filter(|v| !v.1.is_empty()).collect();
        let p = steer::place(net, &r, &led, &net.by_key[&path])?;
        // (among those after the same stop where the way passes it)
        let on_map = |v: &Via| !v.is_straight() && net.by_key.get(&v.path).is_some_and(|l| !l.is_empty());
        let mut k = 0;
        let mut before = p.nth;
        for (i, v) in vias.iter().enumerate() {
            if v.after < p.after || (v.after == p.after && before > 0) {
                k = i + 1;
                before -= usize::from(v.after == p.after && on_map(v));
            }
        }
        to.insert(k, Via { after: p.after, stop: t.stations[p.after], path });
        self.plan(doc, name, vias, to, p.after, false)
    }

    /// A click on path `l` (`there`: all that lie there). What keeps it from being done, if
    /// anything does.
    pub(super) fn click_via(&mut self, doc: &mut Document, name: &str, l: usize, there: Vec<usize>) -> Option<String> {
        let before = doc.timetable.vias(name);
        (self.clicked, self.straight) = (None, None);
        self.make(doc, name, l, before, there)
    }

    fn make(&mut self, doc: &mut Document, name: &str, l: usize, before: Vec<Via>, there: Vec<usize>) -> Option<String> {
        self.blocked = None;
        match self.plan_via(doc, name, l, &before) {
            Ok(p) => {
                self.blocked = p.hint.map(|(why, less)| Blocked { trip: name.to_string(), why, less: Some(less) });
                self.clicked = Some(Clicked { before, after: p.vias.clone(), there, metres: (p.was, p.now) });
                doc.timetable.set_vias(name, p.vias);
                None
            }
            Err(why) => {
                let text = self.net.as_ref().map(|net| short(net, &why));
                if why != Why::Already {
                    self.blocked = Some(Blocked { trip: name.to_string(), why, less: None });
                }
                text
            }
        }
    }

    /// Beside the cursor: what a click there does.
    pub(super) fn led_tip(&self, doc: &Document, name: &str, net: &Network) -> String {
        match self.under.led.as_ref().map(|p| &p.1) {
            Some(Ok(p)) => {
                let stop = |i: usize| doc.timetable.trip(name).and_then(|t| t.stations.get(i)).map(|id| self.stop_name(&doc.timetable, *id)).unwrap_or_default();
                let mut text = if p.out { tr("Click: no waypoint any more", "Щелчок: больше не промежуточная точка").to_string() } else { tr("Click: the bus goes over this lane", "Щелчок: автобус поедет по этой полосе").into() };
                text += &format!("\n«{}» – «{}»: {}", stop(p.leg).trim(), stop(p.leg + 1).trim(), metres(p.was, p.now));
                if let Some((why, less)) = &p.hint {
                    text += &format!("\n{} {less:.0} m {}. {}", tr("A way", "Путь на"), tr("shorter cannot be driven", "короче проехать нельзя"), short(net, why));
                }
                text
            }
            Some(Err(why)) => short(net, why),
            None => String::new(),
        }
    }

    /// What the last click did, and the other paths that lay there.
    pub(super) fn clicked_rows(&mut self, ui: &mut egui::Ui, doc: &mut Document, name: &str) {
        let (Some(c), Some(net)) = (&self.clicked, self.net.clone()) else { return };
        // (not any more: undone, or changed elsewhere)
        if doc.timetable.vias(name) != c.after {
            if !doc.timetable.reroute.contains(&lower(name)) && self.ask.is_none() {
                self.clicked = None;
            }
            return;
        }
        ui.add(egui::Label::new(RichText::new(format!("{}. Ctrl+Z: {}", metres(c.metres.0, c.metres.1), tr("undo", "отменить"))).small().color(pal().text_dim)).wrap());
        if c.there.len() < 2 {
            return;
        }
        ui.add(egui::Label::new(RichText::new(tr("Several paths lie there. Another one was meant?", "Здесь лежит несколько путей. Имелся в виду другой?")).small().color(pal().text_dim)).wrap());
        let mut other = None;
        for (i, &l) in c.there.iter().enumerate().filter(|(_, l)| **l < net.lanes.len()) {
            if ui.add(egui::Button::selectable(i == 0, way::path_name(&net, l)).truncate()).clicked() && i > 0 {
                other = Some(i);
            }
        }
        if let (Some(i), Some(mut c)) = (other, self.clicked.take()) {
            c.there.swap(0, i);
            let l = c.there[0];
            if let Some(text) = self.make(doc, name, l, c.before.clone(), c.there.clone()) {
                // (the one clicked stays)
                c.there.swap(0, i);
                self.clicked = Some(c);
                self.notes.push(text);
            }
        }
    }

    /// Why a way asked for cannot be driven, each path with a button to look at it.
    pub(super) fn blocked_rows(&mut self, ui: &mut egui::Ui, name: &str, actions: &mut Vec<Action>) {
        let (Some(b), Some(net)) = (self.blocked.as_ref().filter(|b| b.trip.eq_ignore_ascii_case(name)), &self.net) else { return };
        let mut close = false;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(less) = b.less {
                ui.add(egui::Label::new(format!("{} {less:.0} m {}", tr("A way", "Путь на"), tr("shorter cannot be driven.", "короче проехать нельзя."))).wrap());
            }
            ui.label(coloured(icons::labelled(Icon::Warning, &short(net, &b.why)), pal().warn));
            let mut seen = Vec::new();
            for l in b.why.lanes() {
                let Some(lane) = net.lanes.get(l).filter(|x| !seen.contains(&x.key)) else { continue };
                seen.push(lane.key);
                if seen.len() > NAMED {
                    break;
                }
                ui.horizontal(|ui| {
                    if ui.button(icons::labelled(Icon::Focus, tr("Show on the map", "Показать на карте"))).clicked() {
                        actions.push(Action::LookAt(lane.point_at(lane.length() / 2.0).truncate()));
                    }
                    ui.add(egui::Label::new(RichText::new(way::path_name(net, l)).small()).truncate());
                });
            }
            close = ui.button(tr("Close", "Закрыть")).clicked();
        });
        if close {
            self.blocked = None;
        }
    }

    /// The shortest way allowed from stop `i` to the next, shown before it is made.
    pub(super) fn ask_straight(&mut self, doc: &Document, name: &str, i: usize) {
        let vias = doc.timetable.vias(name);
        let plan = match doc.timetable.trip(name).and_then(|t| t.stations.get(i).copied()) {
            Some(stop) => {
                let mut to: Vec<Via> = vias.iter().filter(|v| v.after != i).copied().collect();
                to.insert(to.iter().filter(|v| v.after < i).count(), Via::straight(i, stop));
                self.plan(doc, name, &vias, to, i, false)
            }
            None => Err(Why::NoRoad),
        };
        self.blocked = match &plan {
            Ok(p) => p.hint.clone().map(|(why, less)| Blocked { trip: name.to_string(), why, less: Some(less) }),
            Err(why) => Some(Blocked { trip: name.to_string(), why: why.clone(), less: None }),
        };
        self.clicked = None;
        self.straight = Some(Straight { edit: doc.timetable.edit, leg: i, plan });
    }

    /// Between stop `i` and the next, below its row: the waypoints there.
    pub(super) fn via_rows(&mut self, ui: &mut egui::Ui, doc: &mut Document, trip: &str, i: usize, actions: &mut Vec<Action>) {
        let all = doc.timetable.vias(trip);
        let mut drop = None;
        for (k, v) in all.iter().enumerate().filter(|(_, v)| v.after == i) {
            let lane = self.net.as_ref().and_then(|net| net.by_key.get(&v.path)?.first().map(|&l| net.lanes[l].point_at(net.lanes[l].length() / 2.0)));
            ui.horizontal(|ui| {
                ui.add_space(26.0);
                let (icon, text) = if v.is_straight() { (Icon::Route, tr("straightened", "спрямлено").to_string()) } else { (Icon::Junction, format!("{} {} · {} {}", tr("waypoint", "промежуточная точка"), v.path.id, tr("path", "путь"), v.path.path)) };
                let there = lane.is_some() || v.is_straight();
                let text = if there { text } else { format!("{text} ({})", tr("not on the map", "нет на карте")) };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if small_button(ui, Icon::Delete, tr("Take out: the way is as it was before it", "Убрать: путь станет таким, каким был до неё")) {
                        drop = Some(k);
                    }
                    if let Some(p) = lane {
                        if small_button(ui, Icon::Focus, tr("Show on the map", "Показать на карте")) {
                            actions.push(Action::LookAt(p.truncate()));
                        }
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.label(coloured(icons::labelled(icon, &text), if there { pal().text } else { pal().warn }));
                    });
                });
            });
        }
        if let Some(k) = drop {
            let mut v = all;
            v.remove(k);
            (self.clicked, self.straight, self.blocked) = (None, None, None);
            doc.timetable.set_vias(trip, v);
        }
    }

    /// The piece of the way its path number `k` lies in: after which stop.
    pub(super) fn leg_of(&self, name: &str, k: usize) -> Option<usize> {
        let r = self.shown.as_ref().filter(|_| self.steered(name)).map(|s| &s.3)?;
        Some(r.stops.iter().rposition(|s| s.0 <= k).unwrap_or(0).min(r.stops.len() - 2))
    }

    /// The paths of the piece after stop `leg`.
    pub(super) fn paths_of_leg(&self, leg: usize) -> &[usize] {
        let Some(r) = self.shown.as_ref().map(|s| &s.3) else { return &[] };
        match (r.stops.get(leg), r.stops.get(leg + 1)) {
            (Some(a), Some(b)) => r.lanes.get(a.0..=b.0).unwrap_or_default(),
            _ => &[],
        }
    }

    /// The piece after stop `leg` as it is named to the user.
    pub(super) fn leg_name(&self, tt: &Timetable, stations: &[i64], leg: usize) -> String {
        let stop = |i: usize| format!("{}. {}", i + 1, stations.get(i).map(|id| self.stop_name(tt, *id)).unwrap_or_default().trim());
        format!("{} – {}", stop(leg), stop(leg + 1))
    }

    /// Straightening: the piece chosen, here or by a click on the map, and what becomes of it.
    pub(super) fn straight_rows(&mut self, ui: &mut egui::Ui, doc: &mut Document, trip: &str, actions: &mut Vec<Action>) {
        // (something else changed since: what was shown is not what would be made)
        if self.straight.as_ref().is_some_and(|s| s.edit != doc.timetable.edit) {
            self.straight = None;
        }
        if !self.steered(trip) {
            ui.add(egui::Label::new(RichText::new(tr("The route has to lead through all its stops first.", "Сначала маршрут должен пройти через все остановки.")).color(pal().warn)).wrap());
            return;
        }
        let Some(stations) = doc.timetable.trip(trip).map(|t| t.stations.clone()) else { return };
        let was = self.straight.as_ref().map(|s| s.leg);
        let mut leg = was;
        let text = was.map(|i| self.leg_name(&doc.timetable, &stations, i)).unwrap_or_else(|| tr("Choose two stops…", "Выберите две остановки…").into());
        egui::ComboBox::from_id_salt("tt straight leg").selected_text(text).width(ui.available_width() - 8.0).height(360.0).truncate().show_ui(ui, |ui| {
            for i in 0..stations.len().saturating_sub(1) {
                ui.selectable_value(&mut leg, Some(i), self.leg_name(&doc.timetable, &stations, i));
            }
        });
        if let Some(i) = leg.filter(|_| leg != was) {
            self.ask_straight(doc, trip, i);
        }
        let Some(i) = leg else { return };
        let Some(s) = self.straight.as_ref() else { return };
        let (mut yes, mut no) = (false, false);
        egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    match &s.plan {
                        Ok(p) if !p.changes() => {
                            ui.add(egui::Label::new(format!("{} ({:.0} m)", tr("This is the shortest way allowed already", "Это уже кратчайший разрешённый путь"), p.was)).wrap());
                        }
                        Ok(p) => {
                            ui.add(egui::Label::new(RichText::new(metres(p.was, p.now)).strong().color(pal().text_strong)).wrap());
                            if p.now > p.was {
                                ui.add(egui::Label::new(RichText::new(tr("The route now drives against the direction of a lane here. The shortest way allowed is longer.", "Сейчас маршрут едет здесь против направления полосы. Кратчайший разрешённый путь длиннее.")).color(pal().warn)).wrap());
                            }
                            ui.add(egui::Label::new(RichText::new(tr("On the map: green is new, red is left out.", "На карте: зелёное новое, красное убирается.")).small().color(pal().text_dim)).wrap());
                        }
                        Err(_) => {
                            ui.add(egui::Label::new(RichText::new(tr("No way allowed from this stop to the next (see below)", "Нет разрешённого пути от этой остановки до следующей (см. ниже)")).color(pal().warn)).wrap());
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        if let Ok(p) = s.plan.as_ref() {
                            if p.changes() {
                                yes = ui.button(icons::labelled(Icon::Check, tr("Straighten", "Спрямить"))).clicked();
                            }
                            if ui.button(icons::labelled(Icon::Focus, tr("Show on the map", "Показать на карте"))).clicked() {
                                if let Some(net) = &self.net {
                                    let (a, b) = (p.route.stops[i].1, p.route.stops[i + 1].1);
                                    actions.push(Action::LookAt((net.lanes[a.lane].point_at(a.along).truncate() + net.lanes[b.lane].point_at(b.along).truncate()) / 2.0));
                                }
                            }
                        }
                        no = ui.button(if matches!(&s.plan, Ok(p) if p.changes()) { tr("Cancel", "Отмена") } else { tr("Close", "Закрыть") }).clicked();
                    });
                });
        });
        if yes {
            if let Some(Straight { plan: Ok(p), .. }) = self.straight.take() {
                self.clicked = Some(Clicked { before: doc.timetable.vias(trip), after: p.vias.clone(), there: Vec::new(), metres: (p.was, p.now) });
                doc.timetable.set_vias(trip, p.vias);
            }
        } else if no {
            (self.straight, self.blocked) = (None, None);
        }
    }
}
