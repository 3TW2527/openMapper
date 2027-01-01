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

/// What a click on a path does to the way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Mode {
    /// The way goes over it, wherever it lies.
    Via,
    /// It is taken out.
    Remove,
    /// The piece between the two stops round it is straightened, once confirmed.
    Straight,
    /// A path of the way is chosen, the next click leads on from there.
    #[default]
    After,
}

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
    /// No road leads from the way to it (asked for this path and way).
    apart: Option<(usize, Vec<usize>, bool)>,
    /// What it does to a way led by waypoints, for (path, the timetable's count of changes).
    pub led: Option<((usize, u64), Result<super::via::Plan, crate::timetable::steer::Why>)>,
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

/// A row of the list of the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Stop(usize),
    Path(usize),
}

/// The rows of a way of `n` paths, its stops standing on the paths `stop_at`, in their order.
fn rows_of(stop_at: &[usize], n: usize) -> Vec<Row> {
    let mut out = Vec::with_capacity(n + stop_at.len());
    let mut stops = stop_at.iter().enumerate().peekable();
    for k in 0..n {
        while let Some((i, _)) = stops.next_if(|s| *s.1 <= k) {
            out.push(Row::Stop(i));
        }
        out.push(Row::Path(k));
    }
    out
}

/// A path as the lists and the cursor name it.
pub(super) fn path_name(net: &Network, l: usize) -> String {
    let lane = &net.lanes[l];
    let what = if lane.spline { tr("spline", "сплайн") } else { tr("object", "объект") };
    format!("{} {} · {} {} · {:.0} m", what, lane.key.id, tr("path", "путь"), lane.key.path, lane.length())
}

impl TimetableUi {
    /// The lanes the trip drives now: picked by hand, else as found.
    pub(super) fn way_lanes(&self, doc: &Document, name: &str) -> Vec<usize> {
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
        if !doc.timetable.vias(name).is_empty() {
            self.notes.push(tr("The paths of this trip are picked by hand from now on: its waypoints are gone, the way they led stays", "Пути этого рейса теперь выбраны вручную: промежуточных точек больше нет, проложенный ими путь остаётся").into());
        }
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
        let on = self.way_edit && ed.cursor_in_view && self.ask.is_none();
        let (Some(name), Some(doc), true) = (self.trip.clone(), ed.doc.as_ref(), on) else {
            self.under = Under::default();
            return;
        };
        self.under.lanes = self.lanes_here(ed, &name);
        let first = self.under.lanes.first().copied();
        let Some(l) = first else {
            (self.under.preview, self.under.led) = (None, None);
            return;
        };
        if self.way_mode == Mode::Via && self.steered(&name) {
            self.under.preview = None;
            let key = (l, doc.timetable.edit);
            if self.under.led.as_ref().is_none_or(|p| p.0 != key) {
                self.under.led = Some((key, self.plan_via(doc, &name, l, &doc.timetable.vias(&name))));
            }
            return;
        }
        self.under.led = None;
        let lanes = self.way_lanes(doc, &name);
        if lanes.contains(&l) || matches!(self.way_mode, Mode::Remove | Mode::Straight) {
            self.under.preview = None;
            return;
        }
        let key = (l, lanes, self.way_at, self.way_keep);
        if self.under.preview.as_ref().is_some_and(|p| p.0 == key) || self.under.apart.as_ref().is_some_and(|a| a.0 == l && a.1 == key.1 && a.2 == key.3) {
            return;
        }
        let e = self.edited(&key.1, l);
        self.under.apart = (e.is_none() && self.way_mode == Mode::Via).then(|| (l, key.1.clone(), key.3));
        self.under.preview = e.map(|e| (key, e));
    }

    /// The way `lanes` with the path `l` clicked put in where the edits go on (None: no path of
    /// the way is chosen yet).
    fn edited(&self, lanes: &[usize], l: usize) -> Option<way::Edited> {
        let net = self.net.as_ref()?;
        if lanes.is_empty() {
            return Some(way::Edited { lanes: vec![l], at: 0 });
        }
        let stops: Vec<usize> = self.shown.as_ref().filter(|s| s.3.lanes == lanes).map(|s| s.3.stops.iter().map(|x| x.0).collect()).unwrap_or_default();
        if self.way_mode == Mode::Via {
            return way::over(net, lanes, l, &stops);
        }
        match self.way_at? {
            After::Start => Some(way::begin_at(net, lanes, l)),
            After::Path(at) if at < lanes.len() => {
                // (up to the next stop another way may take the place of the old one)
                let next = stops.iter().copied().find(|k| *k > at);
                Some(way::go_on(net, lanes, at, l, next, self.way_keep))
            }
            After::Path(_) => None,
        }
    }

    /// The paths of the way a click on its number `k` takes out: that one, with Shift all from
    /// where the last were taken out up to it.
    fn taken_out(&self, k: usize, shift: bool) -> std::ops::RangeInclusive<usize> {
        match self.way_cut {
            Some(c) if shift && k >= c => c..=k,
            Some(c) if shift => k..=c - 1,
            _ => k..=k,
        }
    }

    /// A click while the paths are edited, see [`Mode`]. When they are edited after one: a click
    /// on a path of the way chooses it, one on another path leads the way over it from there
    /// (see [`way::go_on`]).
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
        let mut say = |text: &str| ed.toasts.push(crate::editor::Toast { text: text.into(), at: std::time::Instant::now(), error: true });
        let on_way = self.next_on_way(&lanes, l);
        match self.way_mode {
            Mode::Remove => {
                // (of paths that lie on each other the one the way drives is meant)
                let Some(k) = there.iter().find_map(|&l| self.next_on_way(&lanes, l)) else {
                    say(tr("That path is not on the route: click a blue one", "Этого пути нет в маршруте: щёлкните синий"));
                    return;
                };
                let out = self.taken_out(k, ed.shift_held);
                let mut v = lanes.clone();
                self.way_cut = Some(*out.start());
                v.drain(out);
                self.change_way(doc, &name, &lanes, &v);
                return;
            }
            Mode::Straight => {
                match there.iter().find_map(|&l| self.next_on_way(&lanes, l)) {
                    None => say(tr("That path is not on the route: click a blue one", "Этого пути нет в маршруте: щёлкните синий")),
                    Some(k) => match self.leg_of(&name, k) {
                        Some(leg) => self.ask_straight(doc, &name, leg),
                        None => say(tr("The route has to lead through all its stops first.", "Сначала маршрут должен пройти через все остановки.")),
                    },
                }
                return;
            }
            Mode::Via if self.steered(&name) => {
                if let Some(text) = self.click_via(doc, &name, l, there) {
                    say(&text);
                }
                return;
            }
            Mode::Via => {
                if on_way.is_some() {
                    say(tr("The route already goes over this lane", "Маршрут уже идёт по этой полосе"));
                } else if !self.put_path(doc, &name, &lanes, l) {
                    say(tr("No road leads from the route to this lane", "От маршрута к этой полосе нет дороги"));
                } else if there.len() > 1 {
                    self.others = Some((lanes, None, there));
                }
                return;
            }
            Mode::After => {}
        }
        if let Some(k) = on_way {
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
        self.change_way(doc, name, lanes, &e.lanes);
        if self.way_mode == Mode::After && self.way_at != Some(After::Start) {
            self.way_at = Some(After::Path(e.at));
        }
        true
    }

    /// The way changed by a click from `lanes` to `to`, and how much longer or shorter it is.
    fn change_way(&mut self, doc: &mut Document, name: &str, lanes: &[usize], to: &[usize]) {
        self.way_change = self.lengths(lanes, to);
        self.set_way(doc, name, to);
        self.way_seen = to.to_vec();
        self.way_reveal = true;
    }

    /// How long two ways are (m).
    fn lengths(&self, a: &[usize], b: &[usize]) -> Option<(f64, f64)> {
        let net = self.net.as_ref()?;
        let long = |v: &[usize]| match v.last() {
            Some(&x) => way::metres(net, v, 0.0, net.lanes[x].length()),
            None => 0.0,
        };
        Some((long(a), long(b)))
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
        // (a piece straightened, until it is confirmed)
        if let Some(Ok(p)) = self.straight.as_ref().map(|s| &s.plan) {
            let (old, new): (std::collections::HashSet<usize>, std::collections::HashSet<usize>) = (self.way_lanes(doc, name).into_iter().collect(), p.route.lanes.iter().copied().collect());
            old.difference(&new).for_each(|&l| draw(l, 1.6, GONE, 0.5));
            new.difference(&old).for_each(|&l| draw(l, 1.6, NEW, 0.55));
        }
        if self.way_edit {
            let lanes = self.way_lanes(doc, name);
            let led = self.under.led.as_ref().and_then(|p| p.1.as_ref().ok()).map(|p| &p.route.lanes);
            if let Some(to) = self.under.preview.as_ref().map(|p| &p.1.lanes).or(led) {
                let (old, new): (std::collections::HashSet<usize>, std::collections::HashSet<usize>) = (lanes.iter().copied().collect(), to.iter().copied().collect());
                old.difference(&new).for_each(|&l| draw(l, 1.6, GONE, 0.5));
                new.difference(&old).for_each(|&l| draw(l, 1.6, NEW, 0.55));
            }
            if self.way_mode == Mode::Remove {
                if let Some(k) = self.under.lanes.iter().find_map(|&l| self.next_on_way(&lanes, l)) {
                    lanes[self.taken_out(k, self.shift)].iter().for_each(|&l| draw(l, 2.4, GONE, 0.7));
                }
                return;
            }
            if self.way_mode == Mode::Straight {
                let leg = self.under.lanes.iter().find_map(|&l| self.next_on_way(&lanes, l)).and_then(|k| self.leg_of(name, k));
                // (the one chosen shows what becomes of it)
                if let Some(leg) = leg.filter(|i| self.straight.as_ref().is_none_or(|s| s.leg != *i)) {
                    self.paths_of_leg(leg).iter().for_each(|&l| draw(l, 1.8, UNDER, 0.65));
                }
                return;
            }
            if let (Mode::After, Some(After::Path(k))) = (self.way_mode, self.way_at) {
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
        let lanes = self.way_lanes(doc, name);
        let k = self.next_on_way(&lanes, l);
        let more = match (self.way_mode, k) {
            (Mode::Remove, _) => match self.under.lanes.iter().find_map(|&l| self.next_on_way(&lanes, l)) {
                Some(k) => {
                    let n = self.taken_out(k, self.shift).count();
                    if n > 1 { format!("{} {n}", tr("Click: takes out paths:", "Щелчок: убирает пути, всего:")) } else { tr("Click: takes this path out", "Щелчок: убирает этот путь").to_string() }
                }
                None => tr("Not on the route: click a blue path", "Не в маршруте: щёлкните синий путь").into(),
            },
            (Mode::Straight, _) => match self.under.lanes.iter().find_map(|&l| self.next_on_way(&lanes, l)).and_then(|k| self.leg_of(name, k)) {
                Some(leg) => {
                    let stations = doc.timetable.trip(name).map(|t| t.stations.clone()).unwrap_or_default();
                    format!("{}\n{}", tr("Click: shows the shortest way allowed between", "Щелчок: покажет кратчайший разрешённый путь между"), self.leg_name(&doc.timetable, &stations, leg))
                }
                None => tr("Not on the route: click a blue path", "Не в маршруте: щёлкните синий путь").into(),
            },
            (Mode::Via, _) if self.under.led.is_some() => self.led_tip(doc, name, net),
            (Mode::Via, Some(_)) => tr("The route already goes over this lane", "Маршрут уже идёт по этой полосе").into(),
            (Mode::Via, None) if self.under.apart.is_some() => tr("No road leads from the route to this lane", "От маршрута к этой полосе нет дороги").into(),
            (Mode::Via, None) => tr("Click: the bus goes over this lane", "Щелчок: автобус поедет по этой полосе").into(),
            (Mode::After, Some(k)) => format!("{} {}", tr("Click: edit after this path, number", "Щелчок: править после этого пути, номер"), k + 1),
            (Mode::After, None) if self.under.preview.is_none() => tr("First click a path of the way (blue)", "Сначала щёлкните путь маршрута (синий)").into(),
            (Mode::After, None) => tr("Click: the way takes it (green new, red left out)", "Щелчок: маршрут пойдёт по нему (зелёное: новое, красное: убирается)").into(),
        };
        text += &format!("\n{more}");
        // (how much a click makes of the way: what is left out may be out of sight)
        if let Some((was, now)) = self.under.preview.as_ref().filter(|_| !lanes.is_empty()).and_then(|(_, e)| self.lengths(&lanes, &e.lanes)) {
            if (now - was).abs() >= 10.0 {
                text += &format!("\n{:.0} m {}", (now - was).abs(), if now > was { tr("longer", "длиннее") } else { tr("shorter", "короче") });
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
        (self.clicked, self.blocked, self.straight) = (None, None, None);
        self.way_edit = on;
        self.way_mode = Mode::After;
        (self.way_at, self.others, self.way_change, self.way_cut) = (None, None, None, None);
        if on {
            self.want_lanes = true;
            self.picking = false;
            self.page = Page::Track;
        }
    }

    /// The same, a click doing what `mode` says.
    pub(super) fn edit_paths_by(&mut self, mode: Mode) {
        self.edit_paths(true);
        self.way_mode = mode;
    }

    /// The trip's way: found along the roads or picked by hand, its paths, and where it breaks.
    pub(super) fn way_section(&mut self, ui: &mut egui::Ui, doc: &mut Document, name: &str, actions: &mut Vec<Action>) {
        if self.net.is_none() {
            return;
        }
        let hand = doc.timetable.by_hand(name);
        let lanes = self.way_lanes(doc, name);
        let mut again = false;
        ui.label(RichText::new(tr("Change the route on the map", "Изменить маршрут на карте")).strong().color(pal().text_strong));
        ui.columns(2, |c| {
            for (n, (mode, icon, label, tip)) in [
                (Mode::Via, Icon::Junction, tr("Waypoint", "Промежуточная точка"), tr("Click a lane: the bus goes over it. Where it fits into the route is worked out for you", "Щёлкните полосу: автобус поедет по ней. Место в маршруте найдётся само")),
                (Mode::Remove, Icon::Delete, tr("Remove paths", "Убрать пути"), tr("Click a path of the route to take it out", "Щёлкните путь маршрута, чтобы убрать его")),
                (Mode::Straight, Icon::Straighten, tr("Straighten", "Спрямить"), tr("Click the route between two stops: shows the shortest way allowed there. Nothing changes until you confirm it", "Щёлкните маршрут между двумя остановками: покажет там кратчайший разрешённый путь. Ничего не меняется, пока вы не подтвердите")),
                (Mode::After, Icon::Route, tr("Edit after a path", "Править после пути"), tr("Choose a path of the route, then click on from there lane by lane: everything before it stays", "Выберите путь маршрута и продолжайте от него полоса за полосой: всё до него останется")),
            ]
            .into_iter()
            .enumerate()
            {
                let ui = &mut c[n % 2];
                let on = self.way_edit && self.way_mode == mode;
                if ui.add_sized([ui.available_width(), 26.0], egui::Button::new(icons::labelled(icon, label)).selected(on).truncate()).on_hover_text(tip).clicked() {
                    if on {
                        self.edit_paths(false);
                    } else {
                        self.edit_paths_by(mode);
                    }
                }
            }
        });
        if self.way_edit {
            self.edit_section(ui, doc, name, &lanes);
            if self.way_edit && self.way_mode == Mode::Straight {
                self.straight_rows(ui, doc, name, actions);
                self.clicked_rows(ui, doc, name);
            }
        }
        if hand && ui.button(icons::labelled(Icon::Route, tr("Find the way automatically", "Найти путь автоматически"))).on_hover_text(tr("Forget the paths picked: the way is found along the roads again", "Забыть выбранные пути: путь снова найдётся по дорогам")).clicked() {
            doc.timetable.set_by_hand(name, None);
            again = true;
        }
        if again {
            self.edit_paths(false);
            self.shown = None;
        }

        let Some(net) = self.net.clone() else { return };
        let net = &*net;
        let mut joined = None;
        // where the way breaks
        let gaps = way::gaps(net, &lanes);
        // (what there is to say scrolls when it is much: the buttons and the list stay in sight)
        egui::ScrollArea::vertical().id_salt(("tt way messages", lower(name))).max_height(MESSAGES).auto_shrink([false, true]).show(ui, |ui| {
        self.blocked_rows(ui, name, actions);
        if hand {
            ui.label(RichText::new(tr("The paths were picked by hand: they are kept when the stops change.", "Пути выбраны вручную: они сохраняются при изменении остановок.")).small().color(pal().text_dim));
        }
        for &(k, m) in &gaps {
            ui.horizontal_wrapped(|ui| {
                let text = format!("{} {} ({:.1} m): {}", tr("The way breaks after path", "Путь прерывается после пути"), k + 1, m, tr("the paths do not join, the bus's GPS loses its way here in the game", "пути не соединены, GPS автобуса в игре здесь теряет маршрут"));
                ui.label(coloured(icons::labelled(Icon::Warning, &text), pal().warn));
                if small_button(ui, Icon::Focus, tr("Show on the map", "Показать на карте")) {
                    actions.push(Action::LookAt(net.lanes[lanes[k]].pts.last().unwrap().truncate()));
                }
                if ui.button(icons::labelled(Icon::Route, tr("Join up", "Соединить"))).on_hover_text(tr("Fills the gap with the shortest way across", "Заполняет разрыв кратчайшим путём")).clicked() {
                    joined = Some(way::join(net, &lanes, k));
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
            let others = doc.timetable.sharers(name);
            if !others.is_empty() {
                let text = format!("{} {}", tr("Track shared with:", "Общий путь с:"), others.join(", "));
                ui.add(egui::Label::new(RichText::new(&text).small().color(pal().text_dim)).truncate()).on_hover_text(text);
            }
        });
        if let Some(j) = joined {
            match j {
                Some(v) => {
                    self.change_way(doc, name, &lanes, &v);
                    self.way_cut = None;
                }
                None => self.notes.push(tr("No road leads across this gap", "Через этот разрыв нет дороги").into()),
            }
            return;
        }
        if lanes.is_empty() {
            return;
        }
        let mut remove: Option<Vec<usize>> = None;
        let mut choose = None;
        let shown = self.shown.as_ref().filter(|s| s.0 == name).map(|s| s.3.clone());
        ui.separator();
        // (where the stops are, to trim the way before the first and after the last)
        let stop_at: Vec<usize> = shown.as_ref().filter(|r| r.lanes == lanes).map(|r| r.stops.iter().map(|s| s.0).collect()).unwrap_or_default();
        let stations = doc.timetable.trip(name).map(|t| t.stations.clone()).unwrap_or_default();
        let stop_text = |i: usize| format!("{}. {}", i + 1, stations.get(i).map(|id| self.stop_name(&doc.timetable, *id)).unwrap_or_default().trim());
        let mut goto = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Paths of the way", "Пути маршрута")).strong().color(pal().text_strong));
            if !stop_at.is_empty() {
                egui::ComboBox::from_id_salt("tt way goto").selected_text(tr("Go to stop…", "К остановке…")).width(200.0).height(360.0).show_ui(ui, |ui| {
                    for i in 0..stop_at.len() {
                        if ui.selectable_label(false, stop_text(i)).clicked() {
                            goto = Some(i);
                        }
                    }
                });
            }
        });
        // (the way begins before its first stop, or goes on after its last one)
        if let (Some(&a), Some(&b)) = (stop_at.first(), stop_at.last()) {
            if a > 0 || b + 1 < lanes.len() {
                ui.horizontal_wrapped(|ui| {
                    if a > 0 && ui.button(icons::labelled(Icon::Cut, tr("Cut before the first stop", "Убрать до первой остановки"))).clicked() {
                        remove = Some(lanes[a..].to_vec());
                    }
                    if b + 1 < lanes.len() && ui.button(icons::labelled(Icon::Cut, tr("Cut after the last stop", "Убрать после последней остановки"))).clicked() {
                        remove = Some(lanes[..=b].to_vec());
                    }
                });
            }
        }
        // (each stop has a row of its own, above the path it stands on)
        let rows = rows_of(&stop_at, lanes.len());
        let chosen = if let (true, Mode::After, Some(After::Path(k))) = (self.way_edit, self.way_mode, self.way_at) { Some(k) } else { None };
        let row = ui.spacing().interact_size.y;
        let mut area = egui::ScrollArea::vertical().id_salt(("tt way list", lower(name))).max_height(self.room_left(ui)).auto_shrink([false, true]);
        if let Some(k) = goto.map(Row::Stop).or(chosen.filter(|_| self.way_reveal).map(Row::Path)).and_then(|r| rows.iter().position(|x| *x == r)) {
            area = area.vertical_scroll_offset(((k as f32 - if goto.is_some() { 0.0 } else { 4.0 }) * (row + ui.spacing().item_spacing.y)).max(0.0));
        }
        area.show_rows(ui, row, rows.len(), |ui, range| {
            for r in &rows[range] {
                let k = match *r {
                    Row::Path(k) => k,
                    Row::Stop(i) => {
                        ui.horizontal(|ui| {
                            ui.label(Icon::Bus.text(14.0).color(pal().accent));
                            ui.add(egui::Label::new(RichText::new(stop_text(i)).color(pal().accent)).truncate());
                        });
                        continue;
                    }
                };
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
        self.way_reveal = false;
        if let Some(k) = choose {
            if !self.way_edit || self.way_mode != Mode::After {
                self.edit_paths(true);
            }
            (self.way_at, self.others, self.way_seen) = (Some(After::Path(k)), None, lanes.clone());
        }
        if let Some(v) = remove {
            self.set_way(doc, name, &v);
            // (what the edits went on after may be another path now)
            (self.way_at, self.others, self.way_change, self.way_cut) = (None, None, None, None);
        }
    }

    /// While the paths are edited: where the next click goes, the other paths where the last one
    /// was, and what it did.
    fn edit_section(&mut self, ui: &mut egui::Ui, doc: &mut Document, name: &str, lanes: &[usize]) {
        let Some(net) = self.net.clone() else { return };
        let net = &*net;
        let wrapped = |ui: &mut egui::Ui, t: RichText| ui.add(egui::Label::new(t).wrap());
        // (undone, or changed elsewhere: the edits go on after the same path, if it is still there)
        if self.way_seen != lanes {
            if let Some(After::Path(k)) = self.way_at {
                let same = self.way_seen.get(k).and_then(|l| lanes.iter().position(|x| x == l));
                self.way_at = if self.way_seen.get(k).is_some() && lanes.get(k) == self.way_seen.get(k) { Some(After::Path(k)) } else { same.map(After::Path) };
            }
            (self.others, self.way_cut, self.way_change) = (None, None, None);
            self.way_seen = lanes.to_vec();
        }
        let mode = self.way_mode;
        let steered = mode == Mode::Via && self.steered(name);
        let (mut at, mut keep, mut other, mut done) = (self.way_at, self.way_keep, None, false);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            match at {
                _ if lanes.is_empty() => {
                    wrapped(ui, RichText::new(tr("Click the first path of the way, then one path after the other.", "Щёлкните первый путь маршрута, затем остальные по порядку.")).color(pal().accent));
                }
                _ if mode == Mode::Via => {
                    wrapped(ui, RichText::new(tr("Click any lane on the map: the bus goes over it, and takes the shortest way allowed from the stop before and to the next. The rest of the route stays.", "Щёлкните любую полосу на карте: автобус поедет по ней, кратчайшим разрешённым путём от предыдущей остановки и до следующей. Остальной маршрут останется.")).color(pal().accent));
                    if steered {
                        wrapped(ui, RichText::new(tr("Click a waypoint (yellow) again to take it out.", "Щёлкните промежуточную точку (жёлтую) ещё раз, чтобы убрать её.")).small().color(pal().text_dim));
                    }
                }
                _ if mode == Mode::Straight => {
                    wrapped(ui, RichText::new(tr("Click the blue route between two stops, or choose them here. The shortest way allowed is shown first; nothing changes until you confirm it.", "Щёлкните синий маршрут между двумя остановками или выберите их здесь. Сначала показывается кратчайший разрешённый путь; ничего не меняется, пока вы не подтвердите.")).color(pal().accent));
                }
                _ if mode == Mode::Remove => {
                    wrapped(ui, RichText::new(tr("Click a blue path on the map: it is taken out.", "Щёлкните синий путь на карте: он будет убран.")).color(pal().accent));
                    let more = if self.way_cut.is_some() { tr("Shift+click another path: everything from here to there goes too. Then join up the gap below, or click lanes with Waypoint.", "Shift+щелчок по другому пути: уберётся всё отсюда до него. Затем соедините разрыв ниже или щёлкните полосы в режиме «Промежуточная точка».") } else { tr("For a long stretch click its first path, then its last one with Shift held.", "Для длинного участка щёлкните его первый путь, затем последний с нажатым Shift.") };
                    wrapped(ui, RichText::new(more).small().color(pal().text_dim));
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
                }
            }
            if !lanes.is_empty() && mode == Mode::After {
                crate::ui::check(ui, &mut keep, tr("Keep detours after it", "Сохранять крюки после него")).on_hover_text(tr("On: the bus goes back to the old way as soon as it can. Off: a much shorter way on to the next stop takes the place of the old one", "Включено: автобус вернётся на прежний маршрут как можно раньше. Выключено: гораздо более короткий путь до следующей остановки заменит прежний"));
            }
            ui.horizontal_wrapped(|ui| {
                done = ui.button(icons::labelled(Icon::Check, tr("Done", "Готово"))).clicked();
                if mode != Mode::After {
                    return;
                }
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
        if steered {
            self.clicked_rows(ui, doc, name);
        }
        if at != self.way_at {
            (self.way_at, self.others) = (at, None);
        }
        self.way_keep = keep;
        if done {
            self.edit_paths(false);
            return;
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_stand_above_their_paths() {
        use Row::{Path, Stop};
        assert_eq!(rows_of(&[1, 1, 3], 4), [Path(0), Stop(0), Stop(1), Path(1), Path(2), Stop(2), Path(3)]);
        assert_eq!(rows_of(&[], 2), [Path(0), Path(1)]);
    }
}
