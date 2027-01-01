//! The Lines window: the map's bus lines, the trips each runs (the stops in order, picked on
//! the map or from a list, and the way between them found along the roads) and its tours
//! (a bus's day of trips with their departure times). The trip being edited is drawn in the
//! view.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::{Color32, RichText, Vec2};
use glam::DVec3;
use omsi_timetable::{Line, Tour, TourTrip, Trip};

use crate::doc::{Document, Sel, TileKey};
use crate::editor::{Editor, Tool};
use crate::i18n::tr;
use crate::ui::{small_button, check_line as check};
use crate::icons::{self, Icon};
use crate::install::Roots;
use crate::render::FrameExtras;
use crate::timetable::network::{Files, Network};
use crate::timetable::route::{self, Problem, Route, Ways};
use crate::timetable::{self, clock, Timetable, ALL_DAYS};
use crate::ui::Action;
use crate::theme::pal;

mod times;
mod trial;
mod detours;
mod share;
mod stoplist;
mod trips;
mod via;
mod way;

const ROUTE: [f32; 4] = [0.25, 0.75, 1.0, 0.95];
const VIA: [f32; 4] = [1.0, 0.85, 0.2, 0.95];

/// How near a click must be to a stop to pick it (m).
const PICK_REACH: f64 = 12.0;

/// A stop of the map: tile, IDCode, its name (the object's label) and where it stands.
#[derive(Clone)]
struct MapStop {
    tile: TileKey,
    id: i64,
    name: String,
    pos: DVec3,
    kind: crate::stops::StopKind,
    /// Its people.
    people: crate::stops::StopSettings,
    /// Which way it points (degrees).
    heading: f64,
    /// The stop that stands for all on its spot (see [`stoplist::same_spot`]).
    spot: i64,
}

/// Which part of a trip is shown: OMSI classic has its track beside the view and its times in
/// the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Part {
    #[default]
    All,
    Track,
    Times,
}

/// What the window keeps between frames.
#[derive(Default)]
pub struct TimetableUi {
    pub open: bool,
    files: Files,
    net: Option<Arc<Network>>,
    net_key: u64,
    net_built: Option<std::time::Instant>,
    stops: Vec<MapStop>,
    line: Option<String>,
    trip: Option<String>,
    tour: Option<usize>,
    /// Clicking stops on the map adds them to the trip.
    picking: bool,
    line_name: String,
    trip_name: String,
    stop_filter: String,
    /// The Vehicles tab of a line is shown; the vehicles the installation has (read once).
    vehicles_tab: bool,
    roots: Option<Vec<std::path::PathBuf>>,
    fleet: Option<std::sync::Arc<crate::traffic::catalogue::Catalogue>>,
    vehicle_filter: String,
    /// The route of the trip shown: (trip, its stops, the roads' and waypoints' key, route).
    shown: Option<(String, Vec<i64>, u64, Route)>,
    /// Trips whose route was found here, with the network it was found on (found again on
    /// saving when the roads changed since).
    routed: HashMap<String, u64>,
    /// What went wrong finding a trip's route.
    problems: HashMap<String, Vec<Problem>>,
    /// What the trips set here drive on (by lower-case name); the others drive on what their
    /// way was found on, or what their stops stand by.
    ways: HashMap<String, Ways>,
    /// The map the state belongs to.
    map: Option<std::path::PathBuf>,
    want_line: Option<String>,
    want_trip: Option<String>,
    /// A new trip is asked for: its paths are picked first (true) or its stops.
    want_new: Option<bool>,
    /// The line's tours are shown (else its trips).
    tours_tab: bool,
    fill_from: (u32, u32),
    fill_to: (u32, u32),
    layover: u32,
    /// The year the holidays are shown of.
    holiday_year: i32,
    holidays_open: bool,
    /// Clicking paths in the view puts them into the trip's way (picked by hand).
    way_edit: bool,
    /// What a click on a path does.
    way_mode: way::Mode,
    /// Where paths were last taken out of the way (the place of the one after them).
    way_cut: Option<usize>,
    /// Where the next path clicked goes into the way.
    way_at: Option<way::After>,
    /// Shift is held (paths up to the one under the cursor are taken out).
    shift: bool,
    /// What follows an edit of the way stays, a detour too.
    way_keep: bool,
    /// The path chosen is scrolled into sight in the list.
    way_reveal: bool,
    /// The trip asked for is new: its stops are picked at once.
    want_pick: bool,
    /// The part of a trip the window shows.
    part: Part,
    /// The path under the cursor.
    under: way::Under,
    /// What the last click with Waypoint did, and a piece straightened that waits for a yes.
    clicked: Option<via::Clicked>,
    straight: Option<via::Straight>,
    /// Why the last way asked for cannot be driven.
    blocked: Option<via::Blocked>,
    /// The map's detours, listed in a window of their own.
    detours: detours::Detours,
    /// Before the last click: the way, where it was edited, and the paths that lay there.
    others: Option<(Vec<usize>, Option<way::After>, Vec<usize>)>,
    /// The way's length before the last edit and after it (m).
    way_change: Option<(f64, f64)>,
    /// The way `way_at` was chosen on (undo may bring another).
    way_seen: Vec<usize>,
    /// The view is to show the paths, as they are to be clicked now.
    want_lanes: bool,
    /// OMSI classic: a trip's stops and track are open in the panel on the right.
    side: bool,
    /// Every trip of the map is listed (not a line's).
    all_trips: bool,
    trip_filter: String,
    /// The trip's time profile shown (its place in the list).
    profile: usize,
    /// How times are reckoned (None: not read from the user's settings yet; kept there).
    pub trial: Option<timetable::retime::Trial>,
    /// New times tried for many trips.
    trying: trial::Trying,
    /// The trip's time is scrolled into sight (`OPENMAPPER_TIMETABLE=<line>:times`).
    see_times: bool,
    /// Whether an edit is for all trips of a track is asked (see [`share`]).
    ask: Option<share::Ask>,
    /// The trip whose edits are for all trips of its track, while it is the one shown.
    for_all: Option<String>,
    ask_now: bool,
    /// Told at the stops, in the list and the view, when switched on: the people there, the other
    /// lines.
    show_people: bool,
    show_lines: bool,
    /// The page of the trip open: its stops or its track.
    page: Page,
    /// The trip's stops as last listed: how many, and the last one.
    listed: Option<(String, usize, Option<i64>)>,
    /// Where the panel on the right begins, and how high it is.
    room: Option<(f32, f32)>,
    /// New trips are saved as type 2 (None: not read from the settings yet).
    pub new_typ2: Option<bool>,
    /// How stop edits change the destination sign (None: not read from the settings yet).
    pub sign_follow: Option<SignFollow>,
    /// The lines at each stop, and when they were read.
    lines_at: HashMap<i64, Vec<String>>,
    lines_read: Option<std::time::Instant>,
    /// Where the labels lie in the view (the last drawn on top).
    label_rects: Vec<(egui::Rect, stoplist::Under)>,
    /// The spot whose stops are all listed in the view.
    spot_open: Option<i64>,
    /// Where the pointer is.
    pointer: Option<egui::Pos2>,
    /// To be told in the window.
    notes: Vec<String>,
}

/// The most height messages take above a list (pt); more of them scroll.
const MESSAGES: f32 = 150.0;

/// A field's text, or a dash.
fn some(s: &str) -> &str {
    if s.trim().is_empty() { "–" } else { s.trim() }
}

/// The first `n` characters of a text, and that it goes on.
fn shortened(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.into() } else { format!("{}…", s.chars().take(n).collect::<String>().trim_end()) }
}

/// What is shown of a trip beside the map: one at a time, each with its buttons at the top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Stops,
    Track,
}

/// How far editing a trip's stops changes its destination sign.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SignFollow {
    /// The sign is only what is typed.
    Never,
    /// It follows the last stop while it is empty or shows the last stop's name.
    Matching,
    /// As `Matching`, but a stop picked on the map always puts its name there.
    #[default]
    Always,
}

impl SignFollow {
    /// Whether the sign takes the new last stop's name: it showed `sign`, the last stop
    /// before was `old_last`, and the stop was picked on the map or not.
    fn takes(self, sign: &str, old_last: Option<&str>, picked: bool) -> bool {
        match self {
            SignFollow::Never => false,
            SignFollow::Always if picked => true,
            _ => sign.trim().is_empty() || old_last == Some(sign.trim()),
        }
    }

    fn label(self) -> &'static str {
        match self {
            SignFollow::Never => tr("Never change it", "Никогда не менять"),
            SignFollow::Matching => tr("Only if empty or the last stop's name", "Только если пусто или название последней остановки"),
            SignFollow::Always => tr("Map picking always replaces it", "Выбор на карте всегда заменяет"),
        }
    }
}

/// What the route shown was found on: the roads and the waypoints.
fn shown_key(net: u64, vias: &[timetable::via::Via], found: bool) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (net, vias, found).hash(&mut h);
    h.finish()
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// The timetable and what its ways are found with.
struct Map<'a> {
    tt: &'a Timetable,
    order: &'a [TileKey],
    left_hand: bool,
}

impl<'a> Map<'a> {
    fn of(doc: &'a Document) -> Map<'a> {
        Map { tt: &doc.timetable, order: &doc.order, left_hand: doc.global.left_hand_traffic }
    }

    /// What trip `name` drives on: as set here, else as its saved way does (None: as its stops
    /// say).
    fn ways(&self, set: &HashMap<String, Ways>, net: &Network, name: &str) -> Option<Ways> {
        set.get(&lower(name)).copied().or_else(|| route::ways_of(self.tt, name, net, self.order))
    }

    /// The way of trip `name` through its stops at `pos`: over its waypoints, along the track it
    /// was read with where it has one (unless it was set here to drive on the other kind of way),
    /// else along the roads.
    fn found(&self, set: &HashMap<String, Ways>, net: &Network, name: &str, pos: &[Option<DVec3>]) -> Route {
        let ways = self.ways(set, net, name);
        if let Some(r) = timetable::via::way(net, self.tt, name, self.order, pos, self.left_hand, ways) {
            return r;
        }
        if let Some(r) = timetable::kept::way(net, self.tt, name, self.order, pos, self.left_hand).filter(|r| ways.is_none() || r.ways == ways) {
            return r;
        }
        route::find_via(net, pos, self.left_hand, ways, &[])
    }

    /// The way of trip `name` as it is shown: `found_here`: found since the map was opened, else
    /// as its file has it.
    fn shown(&self, set: &HashMap<String, Ways>, net: &Network, name: &str, pos: &[Option<DVec3>], found_here: bool) -> Route {
        let saved = || self.tt.track(name).and_then(|t| timetable::way::lanes_of_track(net, &t.entries, self.order).into_iter().collect::<Option<Vec<usize>>>());
        let steered = !self.tt.vias(name).is_empty();
        if self.tt.by_hand(name) && !steered {
            return timetable::way::along(net, &saved().unwrap_or_default(), pos, self.left_hand);
        }
        if pos.len() < 2 {
            return Route::default();
        }
        // (the way saved is shown, not one found anew: it may have been led another way)
        if !(found_here || steered || self.tt.authored(name)) {
            let r = saved().filter(|l| !l.is_empty() && timetable::way::gaps(net, l).is_empty()).map(|l| Route { by_hand: false, ..timetable::way::along(net, &l, pos, self.left_hand) });
            if let Some(r) = r.filter(|r| r.ok()) {
                return r;
            }
        }
        self.found(set, net, name, pos)
    }
}

/// What finds the ways of trips off the window's thread: its own copy of all it needs.
struct Finder {
    net: Arc<Network>,
    tt: Timetable,
    order: Vec<TileKey>,
    left_hand: bool,
    ways: HashMap<String, Ways>,
    routed: std::collections::HashSet<String>,
    at: HashMap<i64, DVec3>,
}

impl Finder {
    /// The way of a trip as it is shown.
    fn way(&self, t: &Trip) -> Route {
        let pos: Vec<Option<DVec3>> = t.stations.iter().map(|id| self.at.get(id).copied()).collect();
        Map { tt: &self.tt, order: &self.order, left_hand: self.left_hand }.shown(&self.ways, &self.net, &t.name, &pos, self.routed.contains(&lower(&t.name)))
    }
}

/// A trip's time (minutes): its first profile's.
fn minutes(t: &Trip) -> f32 {
    t.profiles.first().map(|p| p.factor).filter(|f| *f > 0.0).unwrap_or(10.0)
}

/// The trips a line runs: those its tours name and those that show its number.
fn line_trips(tt: &Timetable, line: &Line) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in line.tours.iter().flat_map(|t| t.trips.iter()) {
        if !out.iter().any(|x| x.eq_ignore_ascii_case(&t.trip)) && tt.trip(&t.trip).is_some() {
            out.push(t.trip.clone());
        }
    }
    for t in tt.trips.iter().filter(|t| t.line.trim().eq_ignore_ascii_case(line.name.trim())) {
        if !out.iter().any(|x| x.eq_ignore_ascii_case(&t.name)) {
            out.push(t.name.clone());
        }
    }
    out
}

/// A label with an icon in a colour.
fn coloured(mut job: egui::text::LayoutJob, c: Color32) -> egui::text::LayoutJob {
    for s in &mut job.sections {
        s.format.color = c;
    }
    job.wrap.max_width = 420.0;
    job
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).strong().color(pal().text_strong));
}

impl TimetableUi {
    pub fn new() -> TimetableUi {
        TimetableUi { fill_from: (6, 0), fill_to: (20, 0), layover: 5, ..Default::default() }
    }

    /// Open the window on a trip.
    pub fn open_trip(&mut self, trip: &str) {
        self.open = true;
        self.want_trip = Some(trip.to_string());
    }

    /// OMSI classic: open a trip's stops and track in the panel on the right.
    pub fn open_side(&mut self, trip: &str) {
        self.side = true;
        self.want_trip = Some(trip.to_string());
    }

    /// OMSI classic: a new trip there, a click in the view adding to it: a path to its track
    /// (`by_paths`), or a stop.
    pub fn new_side(&mut self, by_paths: bool) {
        self.side = true;
        self.want_new = Some(by_paths);
    }

    /// A trip's stops and track are shown in the panel on the right.
    fn beside(&self, ed: &Editor) -> bool {
        self.side && ed.classic.on && ed.classic.tab == crate::classic::Tab::TracksTrips
    }

    /// Nothing is picked in the view any more.
    fn stop_picking(&mut self) {
        self.picking = false;
        self.spot_open = None;
        self.under = Default::default();
        if self.way_edit {
            self.edit_paths(false);
        }
    }

    /// Open the window on a line (`OPENMAPPER_TIMETABLE`, for checks; empty: the first).
    pub fn open_at(&mut self, line: &str) {
        self.open = true;
        let (l, tab) = line.split_once(':').unwrap_or((line, ""));
        self.want_line = Some(l.to_string());
        self.tours_tab = tab == "tours" || tab == "holidays";
        self.holidays_open = tab == "holidays";
        self.see_times = tab == "times";
        self.ask_now = tab == "shared";
        if tab == "try" {
            self.trying.show();
        }
    }

    /// The demo map's line (`OPENMAPPER_DEMO` with `OPENMAPPER_TIMETABLE`): stops on both
    /// sides of its roads, a line there and back through the junction, a tour.
    pub fn demo(&mut self, ed: &mut Editor, roots: Option<&Roots>) {
        let Some(doc) = ed.doc.as_mut() else { return };
        let mut ids = Vec::new();
        for (x, y, name) in [(-150.0, 13.0, "Westend"), (-60.0, 13.0, "Mitte"), (87.0, 150.0, "Nordpark"), (73.0, 140.0, "Nordpark"), (-60.0, 27.0, "Mitte"), (-170.0, 27.0, "Westend")] {
            let id = doc.new_id();
            let k = crate::doc::tile_of(glam::DVec2::new(x, y));
            let org = crate::doc::tile_origin(k);
            let Some(t) = doc.tiles.get_mut(&k) else { continue };
            t.tile.objects.push(omsi_map::MapObject {
                file: "Sceneryobjects\\Generic\\bus_stop.sco".into(),
                id,
                pos: [x - org.x, y - org.y, 0.0],
                flag: 7,
                extra: crate::stops::StopSettings::new_strings(name, Default::default()),
                ..Default::default()
            });
            t.touch_content();
            ids.push(id);
        }
        let tt = &mut doc.timetable;
        let line = tt.add_line("1");
        let there = tt.add_trip(&line, "1_Westend-Nordpark", ids[..3].to_vec());
        let back = tt.add_trip(&line, "1_Nordpark-Westend", ids[3..].to_vec());
        for (t, term) in [(&there, "Nordpark"), (&back, "Westend")] {
            tt.trip_mut(t).unwrap().terminus = term.into();
        }
        // (a time fixed at the middle stop)
        if let Some(p) = tt.trip_mut(&there).and_then(|t| t.profiles.first_mut()) {
            timetable::set_stop_time(p, 3, 1, Some(4.0));
        }
        let l = tt.lines.iter_mut().find(|l| l.name == line).unwrap();
        let mut trips = Vec::new();
        for k in 0..6 {
            trips.push(TourTrip { trip: if k % 2 == 0 { there.clone() } else { back.clone() }, profile: 0, departure: 6.0 * 60.0 + k as f32 * 15.0 });
        }
        l.tours.push(Tour { number: "1".into(), ai_group: String::new(), extra: ALL_DAYS.to_string(), trips });
        add_depot(doc);
        // (and the cars the template's traffic names but does not have)
        if let Some(r) = roots {
            for g in crate::traffic::stock_groups(&r.omsi).into_iter().filter(|g| g.name == "NormalCars") {
                doc.traffic.groups.push(g);
                doc.traffic.touch(crate::traffic::File::AiLists);
            }
        }
        if self.ensure_net(doc, roots) {
            self.reroute(doc);
        }
        for t in [&there, &back] {
            log::info!("demo: trip {t}: {:?}", self.problems.get(&lower(t)).map(|p| format!("{p:?}")).unwrap_or_else(|| "route found".into()));
        }
        self.map = Some(doc.dir.clone());
        self.select_line(&doc.timetable, Some(line));
    }

    /// The car lanes and stops of the map, read again when its tiles changed (at most
    /// once a second while they keep changing).
    fn ensure_net(&mut self, doc: &Document, roots: Option<&Roots>) -> bool {
        if !self.files.has_roots() {
            match roots {
                Some(r) => self.files = Files::new(vec![r.content.clone(), r.omsi.clone()]),
                None => return false,
            }
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (k, t) in &doc.tiles {
            k.hash(&mut h);
            t.content_rev.hash(&mut h);
        }
        doc.order.hash(&mut h);
        let key = h.finish();
        if self.net.is_some() && key == self.net_key {
            return true;
        }
        if self.net.is_some() && self.net_built.map(|t| t.elapsed().as_secs_f32() < 1.0).unwrap_or(false) {
            return true;
        }
        let t0 = std::time::Instant::now();
        let net = Network::build(doc, &mut self.files);
        log::info!("timetable: {} lanes, {} stops ({:.0} ms)", net.lanes.len(), net.stops.len(), t0.elapsed().as_secs_f64() * 1000.0);
        self.stops = net
            .stops
            .iter()
            .map(|&(tile, id, pos)| {
                // (the strings of a stop on a spline are its attachment's)
                let strings: &[String] = doc.object(tile, id).map(|o| o.extra.as_slice()).or_else(|| doc.tiles.get(&tile).and_then(|t| t.tile.spline_attachments.iter().find(|a| a.id == id)).map(|a| a.strings.as_slice())).unwrap_or(&[]);
                // (one hung on another object turns with it)
                let heading = doc.object(tile, id).map(|o| o.rot[0] + o.parent_id.and_then(|p| doc.object(tile, p)).map_or(0.0, |p| p.rot[0])).or_else(|| doc.attachment(tile, id).map(|a| a.rot[0])).unwrap_or(0.0);
                MapStop { tile, id, pos, heading, spot: id, name: strings.first().cloned().unwrap_or_default(), kind: crate::stops::StopSettings::read(strings).kind, people: crate::stops::StopSettings::read(strings) }
            })
            .collect();
        self.stops.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
        stoplist::same_spot(&mut self.stops);
        self.net = Some(Arc::new(net));
        self.net_key = key;
        self.net_built = Some(std::time::Instant::now());
        true
    }

    fn stop_name(&self, tt: &Timetable, id: i64) -> String {
        self.stops.iter().find(|s| s.id == id).map(|s| s.name.clone()).or_else(|| tt.stop_name(id).map(str::to_string)).unwrap_or_else(|| format!("#{id}"))
    }

    /// Find the routes of the trips whose stops changed and keep them in the timetable.
    fn reroute(&mut self, doc: &mut Document) {
        if self.net.is_none() {
            return;
        }
        let names: Vec<String> = std::mem::take(&mut doc.timetable.reroute).into_iter().collect();
        for name in names {
            let Some(net) = self.net.clone() else { return };
            let net = &*net;
            let Some(trip) = doc.timetable.trip(&name).cloned() else { continue };
            let was = doc.timetable.track(&trip.name).map(|t| t.entries.clone());
            let steered = !doc.timetable.vias(&name).is_empty();
            // (its last waypoint taken out: it has what it had before the first)
            if !steered && doc.timetable.put_back(&name) {
                self.problems.remove(&name);
                self.routed.remove(&name);
                self.shown = None;
                self.others_follow(doc, &trip.name, was);
                continue;
            }
            if doc.timetable.by_hand(&name) && !steered {
                // (paths picked by hand stay: the stops are found along them again)
                if let Some(lanes) = way::saved_lanes(net, doc, &name) {
                    let r = way::keep_by_hand(net, &mut self.files, doc, &name, &lanes);
                    if r.problems.is_empty() {
                        self.problems.remove(&name);
                    } else {
                        self.problems.insert(name.clone(), r.problems);
                    }
                }
                self.others_follow(doc, &trip.name, was);
                continue;
            }
            if trip.stations.len() < 2 {
                self.problems.remove(&name);
                continue;
            }
            let pos: Vec<Option<DVec3>> = trip.stations.iter().map(|id| timetable::stop_world(doc, &mut self.files, *id)).collect();
            let r = Map::of(doc).found(&self.ways, net, &name, &pos);
            let ok = r.ok();
            if ok {
                let track = r.track(net, &doc.order);
                let links = r.links(net, &doc.order, &trip.stations);
                doc.timetable.set_route(&trip.name, track, links, r.placed());
                self.problems.remove(&name);
            } else {
                self.problems.insert(name.clone(), r.problems.clone());
            }
            self.routed.insert(name, self.net_key);
            if ok {
                self.others_follow(doc, &trip.name, was);
            }
        }
    }

    /// Before the map is saved: the stop list follows the map's stops, and the routes of
    /// the trips made here are found again where the roads changed since.
    pub fn before_save(&mut self, doc: &mut Document, roots: Option<&Roots>) {
        // (a map whose roads changed: the trips over them may run on lanes no longer there)
        let roads_changed = !doc.timetable.trips.is_empty() && doc.tiles.values().any(|t| t.dirty);
        if !(doc.timetable.dirty || roads_changed) || !self.ensure_net(doc, roots) {
            return;
        }
        // (no waiting a second: the save wants the roads as they are)
        self.net_built = None;
        self.ensure_net(doc, roots);
        if let Some(net) = &self.net {
            let on_map: std::collections::HashSet<i64> = doc.tiles.values().flat_map(|t| t.tile.splines.iter().filter(|s| !s.deleted).map(|s| s.id).chain(t.tile.objects.iter().map(|o| o.id)).chain(t.tile.spline_attachments.iter().map(|a| a.id))).collect();
            let changed: std::collections::HashSet<usize> = doc.order.iter().enumerate().filter(|(_, k)| doc.tiles.get(k).map(|t| t.dirty).unwrap_or(false)).map(|(i, _)| i).collect();
            for name in route::stale_trips(&doc.timetable, net, &doc.order, &on_map, &changed) {
                log::info!("timetable: the way of {name} is found again (its roads changed)");
                doc.timetable.reroute.insert(name.to_lowercase());
            }
        }
        for (name, key) in &self.routed {
            if *key != self.net_key {
                doc.timetable.reroute.insert(name.clone());
            }
        }
        self.reroute(doc);
        let ids: Vec<(TileKey, i64)> = self.stops.iter().map(|s| (s.tile, s.id)).collect();
        let entries = timetable::stop_entries(doc, &ids);
        doc.timetable.sync_stops(entries);
    }

    /// The trip being edited, drawn in the view: its route and its stops (the first one
    /// green, the last one red).
    pub fn overlay(&self, ed: &Editor, cam: &crate::camera::Camera, x: &mut FrameExtras) {
        if !self.open && !self.beside(ed) {
            return;
        }
        let (Some(doc), Some(net)) = (&ed.doc, &self.net) else { return };
        let w = (cam.distance * 0.004).clamp(0.08, 6.0) as f32;
        if let Some((name, stations, _, r)) = &self.shown {
            let pts = r.polyline(net);
            let lift = DVec3::Z * 0.45;
            let gaps = crate::timetable::way::gaps(net, &r.lanes);
            // (no line across a gap: nothing is driven there)
            let across: Vec<(DVec3, DVec3)> = gaps.iter().map(|&(k, _)| (*net.lanes[r.lanes[k]].pts.last().unwrap(), net.lanes[r.lanes[k + 1]].pts[0])).collect();
            for s in pts.windows(2).filter(|s| !across.contains(&(s[0], s[1]))) {
                crate::editor::line(&mut x.overlay, cam, s[0] + lift, s[1] + lift, w * 1.2, ROUTE);
            }
            // where the way breaks
            for (k, _) in gaps {
                let end = *net.lanes[r.lanes[k]].pts.last().unwrap();
                crate::editor::disc(&mut x.overlay, cam, end + DVec3::Z * 0.5, w * 7.0, [1.0, 0.25, 0.2, 0.95]);
            }
            // its waypoints
            for v in doc.timetable.vias(name) {
                let Some(l) = net.by_key.get(&v.path).and_then(|l| l.iter().find(|l| r.lanes.contains(l)).or(l.first())) else { continue };
                for s in net.lanes[*l].pts.windows(2) {
                    crate::editor::line(&mut x.overlay, cam, s[0] + lift, s[1] + lift, w * 2.0, VIA);
                }
                crate::editor::disc(&mut x.overlay, cam, net.lanes[*l].point_at(net.lanes[*l].length() / 2.0) + DVec3::Z * 0.5, w * 6.0, VIA);
            }
            let n = stations.len();
            for (i, id) in stations.iter().enumerate() {
                let Some(s) = self.stops.iter().find(|s| s.id == *id) else { continue };
                let c = if i == 0 {
                    [0.35, 0.85, 0.45, 0.95]
                } else if i + 1 == n {
                    [0.95, 0.3, 0.25, 0.95]
                } else {
                    [1.0, 1.0, 1.0, 0.9]
                };
                crate::editor::disc(&mut x.overlay, cam, s.pos + DVec3::Z * 0.3, w * 5.0, c);
            }
        }
        if self.way_edit || self.straight.is_some() {
            self.overlay_paths(doc, net, cam, w, x);
        }
        // the stops that can be picked
        if self.picking {
            for s in &self.stops {
                crate::editor::disc(&mut x.overlay, cam, s.pos + DVec3::Z * 0.2, w * 8.0, [0.96, 0.5, 0.19, 0.35]);
            }
        }
    }

    pub fn window(&mut self, ctx: &egui::Context, ed: &mut Editor, roots: Option<&Roots>, actions: &mut Vec<Action>) {
        let Some(dir) = ed.doc.as_ref().map(|d| d.dir.clone()) else {
            self.open = false;
            return;
        };
        if self.map.as_ref() != Some(&dir) {
            // another map: start afresh
            let (open, want_line, want_trip, want_new, tours_tab, holidays_open) = (self.open, self.want_line.take(), self.want_trip.take(), self.want_new.take(), self.tours_tab, self.holidays_open);
            *self = TimetableUi { side: self.side && (want_trip.is_some() || want_new.is_some()), open, want_line, want_trip, want_new, tours_tab, holidays_open, see_times: self.see_times, ask_now: self.ask_now, show_people: self.show_people, show_lines: self.show_lines, page: self.page, map: Some(dir), trial: self.trial, trying: self.trying.afresh(), ..TimetableUi::new() };
        }
        let side = self.beside(ed);
        // (OMSI classic: the window is for the timetable, stops and paths are picked beside it)
        if !side && (!self.open || ed.classic.on) {
            self.stop_picking();
            ed.pick_mode = false;
        }
        if !self.open && !side {
            return;
        }
        self.roots = roots.map(|r| vec![r.content.clone(), r.omsi.clone()]);
        let Some(doc) = ed.doc.as_mut() else { return };
        self.ensure_net(doc, roots);
        self.reroute(doc);
        for text in self.notes.drain(..) {
            ed.toasts.push(crate::editor::Toast { text, at: std::time::Instant::now(), error: true });
        }
        if let Some(w) = self.want_line.take() {
            let tt = &doc.timetable;
            let l = tt.lines.iter().find(|l| l.name.eq_ignore_ascii_case(&w)).or(tt.lines.first()).map(|l| l.name.clone());
            self.select_line(tt, l);
            self.tour = tt.lines.iter().find(|l| Some(&l.name) == self.line.as_ref()).filter(|l| !l.tours.is_empty()).map(|_| 0);
        }
        if let Some(t) = self.want_trip.take() {
            let tt = &doc.timetable;
            let l = tt.lines.iter().find(|l| line_trips(tt, l).iter().any(|x| x.eq_ignore_ascii_case(&t))).map(|l| l.name.clone());
            self.select_line(tt, l);
            self.tours_tab = false;
            self.all_trips = self.line.is_none();
            self.select_trip(Some(t));
            self.picking = std::mem::take(&mut self.want_pick);
            if self.picking {
                self.page = Page::Stops;
            }
        }
        // (what it was before this frame's edits, for undo)
        let before = doc.timetable.clone();
        let traffic_before = doc.traffic.clone();
        let ways_before = self.ways.clone();
        if std::mem::take(&mut self.ask_now) {
            self.ask_at_once(doc);
        }
        self.ask_shared(ctx, doc);
        if let Some(by_paths) = self.want_new.take() {
            let name = doc.timetable.add_trip("", if by_paths { "Track" } else { "Trip" }, Vec::new());
            self.typ_of_new(doc, &name);
            self.show_all_trips(&doc.timetable);
            self.trip_filter.clear();
            self.select_trip(Some(name));
            self.open_page(if by_paths { Page::Track } else { Page::Stops });
            self.edit_paths(by_paths);
            self.picking = !by_paths;
        }
        self.pointer = ctx.pointer_latest_pos();
        self.pick_from_view(ed);
        let mut open = self.open;
        // (OMSI classic: at the side, the roads and stops to click in sight beside it)
        let classic = ed.classic.on;
        let (id, pos, size) = if classic { ("timetable window classic", [8.0, 74.0], [560.0, 640.0]) } else { ("timetable window", [310.0, 70.0], [760.0, 760.0]) };
        let was_open = open;
        egui::Window::new(icons::labelled(Icon::Bus, tr("Lines and timetable", "Линии и расписание")))
            .id(egui::Id::new(id))
            .open(&mut open)
            .default_pos(pos)
            .default_size(size)
            .min_width(if classic { 480.0 } else { 560.0 })
            .resizable(true)
            .show(ctx, |ui| self.contents(ui, ed, actions));
        // (it may have been opened or closed from inside too)
        self.open &= open;
        if was_open && !self.open && !side {
            self.stop_picking();
            ed.pick_mode = false;
        }
        if let Some(doc) = ed.doc.as_mut() {
            self.hold_edits(doc, &before, ways_before);
        }
        let Some(doc) = ed.doc.as_ref() else { return };
        // (a depot added for tours that all name a group changes only the traffic: a step too)
        let timetable = !before.same_content(&doc.timetable);
        let traffic = (traffic_before != doc.traffic).then_some(traffic_before);
        if timetable || traffic.is_some() {
            ed.history.push_snapshot(tr("Edit timetable", "Правка расписания"), crate::history::Snapshot { timetable: timetable.then_some(before), traffic, ..Default::default() });
        }
        self.read_lines(&doc.timetable);
        self.update_shown(ed);
        self.shift = ed.shift_held;
        self.hover_path(ed);
        self.path_tip(ctx, ed);
        self.detours_window(ctx, ed, actions);
        self.trial_window(ctx, ed);
    }

    /// OMSI classic: the stops and the track of the trip chosen, in the panel on the right.
    /// False: none is, the panel shows its lists.
    pub fn panel(&mut self, ui: &mut egui::Ui, ed: &mut Editor, actions: &mut Vec<Action>) -> bool {
        if !self.side {
            return false;
        }
        // (one asked for this frame is chosen when the window's part of the frame comes)
        if self.want_trip.is_some() || self.want_new.is_some() {
            return true;
        }
        let Some(trip) = self.trip.clone().filter(|t| ed.doc.as_ref().is_some_and(|d| d.timetable.trip(t).is_some())) else {
            self.side = false;
            return false;
        };
        // (the lists fill what is left of it: their buttons stay in sight above them)
        self.room = Some((ui.cursor().top(), ui.clip_rect().height() - 30.0));
        let (mut back, mut times, mut detours) = (false, false, false);
        ui.horizontal_wrapped(|ui| {
            back = ui.button(icons::labelled(Icon::Undo, tr("All trips and tracks", "Все рейсы и пути"))).clicked();
            times = ui.button(icons::labelled(Icon::Schedule, tr("Times and tours…", "Время и выходы…"))).on_hover_text(tr("The timetable's window, on this trip", "Окно расписания на этом рейсе")).clicked();
            detours = self.detours_button(ui);
        });
        if back {
            self.side = false;
            self.stop_picking();
            ed.pick_mode = false;
            return false;
        }
        if times {
            self.open_trip(&trip);
        }
        if detours {
            self.detours.open = true;
        }
        let Some(doc) = ed.doc.as_mut() else { return false };
        // (its edits are a step of their own to undo, as the window's are)
        let (before, ways) = (doc.timetable.clone(), self.ways.clone());
        self.trip_panel(ui, doc, &trip, Part::Track, &mut ed.toasts, actions);
        self.room = None;
        self.hold_edits(doc, &before, ways);
        if !before.same_content(&doc.timetable) {
            ed.history.push_snapshot(tr("Edit timetable", "Правка расписания"), crate::history::Snapshot { timetable: Some(before), ..Default::default() });
        }
        true
    }

    /// While picking, a click on the map (the editor's pick mode: nothing is selected or
    /// moved) adds the stop under the cursor, or the one nearest it, to the trip.
    fn pick_from_view(&mut self, ed: &mut Editor) {
        ed.pick_mode = self.picking || self.way_edit;
        if !ed.pick_mode {
            ed.picked = None;
            return;
        }
        if self.ask.is_some() {
            ed.picked = None;
            return;
        }
        if std::mem::take(&mut self.want_lanes) {
            ed.show_lanes = true;
        }
        if ed.tool != Tool::Select {
            ed.set_tool(Tool::Select);
        }
        if self.way_edit {
            self.click_path(ed);
            return;
        }
        let Some((hit, at)) = ed.picked.take() else { return };
        let Some(trip) = self.trip.clone() else { return };
        // (a label is its stop, however many stops lie on the spot)
        let label = self.pointer.and_then(|p| self.label_under(p));
        if let Some(stoplist::Under::Spot(spot)) = label {
            self.spot_open = if self.spot_open == Some(spot) { None } else { Some(spot) };
            return;
        }
        // (the mark under the cursor, before what the cursor meets on the way to it: a roof or a
        // bridge over the stops is not where they stand)
        let mark = ed.aim.and_then(|ray| stoplist::mark_under(&self.stops, ray));
        let hit = match hit {
            _ if label.is_some() => label.map(|l| l.id()),
            _ if mark.is_some() => mark,
            Some(Sel::Object(_, id) | Sel::Attached(_, id)) if self.stops.iter().any(|s| s.id == id) => Some(id),
            _ => at.and_then(|p| {
                self.stops.iter().map(|s| (s.id, (s.pos - p).truncate().length())).filter(|(_, d)| *d < PICK_REACH).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
            }),
        };
        let open = self.spot_open.take();
        let Some(id) = hit else {
            if open.is_some() {
                return;
            }
            ed.toast(tr("No bus stop there: click one of the orange marks", "Здесь нет остановки: кликните по оранжевой метке"));
            return;
        };
        // (the stop itself clicked: its line's, where several stand there, and none unasked)
        let id = match ed.doc.as_ref().filter(|_| label.is_none()).map(|d| self.own_of_spot(&d.timetable, &trip, id)) {
            Some(Err(spot)) => {
                self.spot_open = Some(spot);
                ed.toast(tr("Several stops stand there, none of them this line's alone: click the one you want in the list", "Здесь стоит несколько остановок, и ни одна не принадлежит только этой линии: выберите нужную в списке"));
                return;
            }
            Some(Ok(own)) => own,
            None => id,
        };
        let Some(doc) = ed.doc.as_mut() else { return };
        let terminus = self.stop_name(&doc.timetable, id);
        let follow = self.sign_follow.unwrap_or_default();
        if let Some(t) = doc.timetable.trip_mut(&trip) {
            if t.stations.last() == Some(&id) {
                return;
            }
            let old_last = t.stations.last().map(|id| self.stop_name_raw(id));
            if follow.takes(&t.terminus, old_last.as_deref(), true) {
                t.terminus = terminus;
            }
            t.stations.push(id);
        }
        doc.timetable.touch_route(&trip);
    }

    /// The route of the trip being edited, found again when it or the roads changed.
    fn update_shown(&mut self, ed: &Editor) {
        let (Some(doc), Some(net)) = (&ed.doc, &self.net) else { return };
        let Some(trip) = self.trip.as_ref().and_then(|n| doc.timetable.trip(n)) else {
            self.shown = None;
            return;
        };
        let vias = doc.timetable.vias(&trip.name);
        // (found here, else as its file has it)
        let found_here = self.routed.contains_key(&lower(&trip.name));
        let state = shown_key(self.net_key, &vias, found_here);
        // (a way picked by hand is as saved, read again every frame, being cheap)
        let by_hand = doc.timetable.by_hand(&trip.name) && vias.is_empty();
        if let Some((n, s, k, _)) = &self.shown {
            if n == &trip.name && s == &trip.stations && *k == state && !by_hand {
                return;
            }
        }
        let pos = self.stands(&trip.stations);
        let r = Map::of(doc).shown(&self.ways, net, &trip.name, &pos, found_here);
        self.shown = Some((trip.name.clone(), trip.stations.clone(), state, r));
    }

    fn finder(&self, doc: &Document) -> Option<Finder> {
        Some(Finder {
            net: self.net.clone()?,
            tt: doc.timetable.clone(),
            order: doc.order.clone(),
            left_hand: doc.global.left_hand_traffic,
            ways: self.ways.clone(),
            routed: self.routed.keys().cloned().collect(),
            at: self.stops.iter().map(|s| (s.id, s.pos)).collect(),
        })
    }

    /// Where stops stand on the map.
    fn stands(&self, stations: &[i64]) -> Vec<Option<DVec3>> {
        stations.iter().map(|id| self.stops.iter().find(|s| s.id == *id).map(|s| s.pos)).collect()
    }

    fn contents(&mut self, ui: &mut egui::Ui, ed: &mut Editor, actions: &mut Vec<Action>) {
        self.part = if ed.classic.on { Part::Times } else { Part::All };
        let Some(doc) = ed.doc.as_mut() else { return };
        if self.net.is_none() {
            ui.label(RichText::new(tr("The roads can't be read without the OMSI 2 folder.", "Без папки OMSI 2 дороги не прочитать.")).color(pal().warn));
        }
        if self.stops.len() < 2 {
            ui.label(RichText::new(tr("A line needs at least two bus stops on the map: place them with Game logic > Bus stops, beside a road.", "Линии нужны хотя бы две остановки на карте: поставьте их через Служебное > Остановки, рядом с дорогой.")).color(pal().warn));
        }
        ui.horizontal(|ui| {
            if self.detours_button(ui) {
                self.detours.open = true;
            }
            if ui.button(icons::labelled(Icon::Schedule, tr("Try new times…", "Примерить новые времена…"))).on_hover_text(tr("Trip times reckoned for a trip, a line or the whole map, shown beside those the map has. Nothing changes until you apply them", "Времена рейсов для рейса, линии или всей карты, рядом с теми, что есть. Ничего не меняется, пока вы их не примените")).clicked() {
                self.trying.show();
            }
        });
        ui.horizontal_top(|ui| {
            // the lines
            ui.vertical(|ui| {
                ui.set_width(150.0);
                heading(ui, tr("Lines", "Линии"));
                egui::ScrollArea::vertical().id_salt("tt lines").max_height(ui.available_height() - 34.0).show(ui, |ui| {
                    let mut names: Vec<String> = doc.timetable.lines.iter().map(|l| l.name.clone()).collect();
                    names.sort_by_key(|n| (n.len(), n.to_lowercase()));
                    if names.is_empty() {
                        ui.label(RichText::new(tr("No lines yet: New line below makes one.", "Линий пока нет: «Новая линия» ниже создаёт её.")).color(pal().text_dim));
                    }
                    for n in names {
                        let on = self.line.as_deref() == Some(&n);
                        if ui.add(egui::Button::selectable(on, icons::labelled(Icon::Bus, &n)).min_size(Vec2::new(140.0, 0.0))).clicked() && !on {
                            self.select_line(&doc.timetable, Some(n));
                        }
                    }
                    ui.add_space(6.0);
                    let all = format!("{} ({})", tr("All trips", "Все рейсы"), doc.timetable.trips.len());
                    if ui.add(egui::Button::selectable(self.all_trips, icons::labelled(Icon::Route, &all)).min_size(Vec2::new(140.0, 0.0))).on_hover_text(tr("Every trip of the map, those no tour drives too", "Все рейсы карты, и те, по которым не ездит ни один выход")).clicked() && !self.all_trips {
                        self.show_all_trips(&doc.timetable);
                    }
                });
                if ui.button(icons::labelled(Icon::Add, tr("New line", "Новая линия"))).clicked() {
                    let n = (1..).map(|i| i.to_string()).find(|n| !doc.timetable.lines.iter().any(|l| l.name.eq_ignore_ascii_case(n))).unwrap();
                    let name = doc.timetable.add_line(&n);
                    self.select_line(&doc.timetable, Some(name));
                }
            });
            ui.separator();
            ui.vertical(|ui| {
                egui::ScrollArea::vertical().id_salt("tt line").show(ui, |ui| {
                    ui.set_min_width(300.0);
                    match self.line.clone() {
                        _ if self.all_trips => self.all_trips_panel(ui, doc, &mut ed.toasts, actions),
                        Some(l) if doc.timetable.lines.iter().any(|x| x.name == l) => self.line_panel(ui, doc, &l, &mut ed.toasts, actions),
                        _ => {
                            self.line = None;
                            ui.add_space(20.0);
                            ui.label(RichText::new(tr("Pick a line on the left, or make a new one.\n\nA line has trips (a way from stop to stop) and tours (one bus's day: which trip it drives when).", "Выберите линию слева или создайте новую.\n\nУ линии есть рейсы (путь от остановки к остановке) и выходы (день одного автобуса: какой рейс и когда)."))
                                .color(pal().text_dim));
                        }
                    }
                });
            });
        });
    }

    fn select_line(&mut self, tt: &Timetable, name: Option<String>) {
        self.line_name = name.clone().unwrap_or_default();
        self.line = name;
        self.tour = None;
        self.picking = false;
        self.all_trips = false;
        let first = self.line.as_ref().and_then(|l| tt.lines.iter().find(|x| &x.name == l)).map(|l| line_trips(tt, l)).and_then(|t| t.into_iter().next());
        self.select_trip(first);
    }

    fn select_trip(&mut self, name: Option<String>) {
        self.trip_name = name.clone().unwrap_or_default();
        self.trip = name;
        self.for_all = None;
        self.picking = false;
        self.edit_paths(false);
        self.way_keep = false;
        self.spot_open = None;
        (self.straight, self.blocked) = (None, None);
        self.profile = 0;
    }

    fn line_panel(&mut self, ui: &mut egui::Ui, doc: &mut Document, line: &str, toasts: &mut Vec<crate::editor::Toast>, actions: &mut Vec<Action>) {
        let toast = |toasts: &mut Vec<crate::editor::Toast>, t: &str| toasts.push(crate::editor::Toast { text: t.to_string(), at: std::time::Instant::now(), error: true });
        // the line itself
        ui.horizontal(|ui| {
            ui.label(tr("Line", "Линия"));
            let r = ui.add(egui::TextEdit::singleline(&mut self.line_name).desired_width(90.0));
            if r.lost_focus() && self.line_name != line {
                match doc.timetable.rename_line(line, &self.line_name) {
                    Some(n) => self.line = Some(n),
                    None => {
                        toast(toasts, tr("That name is taken or can't be a file name", "Это имя занято или не годится для файла"));
                        self.line_name = line.to_string();
                    }
                }
            }
            if small_button(ui, Icon::Copy, tr("A copy of the line with its trips and tours (a variant to change)", "Копия линии с её рейсами и выходами (вариант для изменений)")) {
                if let Some(n) = doc.timetable.duplicate_line(line) {
                    self.line_name = n.clone();
                    self.line = Some(n);
                    self.trip = None;
                    return;
                }
            }
            if small_button(ui, Icon::Delete, tr("Delete the line and its trips", "Удалить линию и её рейсы")) {
                doc.timetable.delete_line(line);
                self.line = None;
                self.trip = None;
            }
        });
        let Some(li) = doc.timetable.lines.iter().position(|l| Some(&l.name) == self.line.as_ref()) else { return };
        let line = doc.timetable.lines[li].name.clone();
        let mut user = doc.timetable.lines[li].user_allowed;
        if check(ui, user, tr("Players can drive it", "Игрок может её водить")) {
            user = !user;
            doc.timetable.lines[li].user_allowed = user;
            doc.timetable.touch_line(&line);
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.add(egui::Button::selectable(!self.tours_tab && !self.vehicles_tab, icons::labelled(Icon::Route, tr("Trips", "Рейсы")))).clicked() {
                self.tours_tab = false;
                self.vehicles_tab = false;
            }
            if ui.add(egui::Button::selectable(self.tours_tab, icons::labelled(Icon::Schedule, tr("Tours and times", "Выходы и время")))).clicked() {
                self.tours_tab = true;
                self.vehicles_tab = false;
                self.picking = false;
            }
            if ui.add(egui::Button::selectable(self.vehicles_tab, icons::labelled(Icon::Bus, tr("Vehicles", "Транспорт")))).on_hover_text(tr("Which buses drive this line", "Какие автобусы ходят по этой линии")).clicked() {
                self.vehicles_tab = !self.vehicles_tab;
                self.tours_tab = false;
                self.picking = false;
            }
        });
        ui.separator();
        if self.vehicles_tab {
            self.vehicles_panel(ui, doc, &line);
            return;
        }
        let trips = line_trips(&doc.timetable, &doc.timetable.lines[li]);
        if self.tours_tab {
            ui.label(RichText::new(tr("A tour is one bus's day: the trips it drives, one after the other, and when each leaves.", "Выход: день одного автобуса: рейсы, которые он едет друг за другом, и время отправления каждого.")).small().color(pal().text_dim));
            self.holidays_panel(ui, &mut doc.timetable);
            ui.add_space(4.0);
            self.tours_panel(ui, doc, li, &trips);
            return;
        }
        ui.label(RichText::new(tr("A trip is one way along the line: its stops in order. Most lines have two, there and back.", "Рейс: одна поездка по линии: остановки по порядку. Обычно их два: туда и обратно.")).small().color(pal().text_dim));
        for t in &trips {
            let Some(trip) = doc.timetable.trip(t) else { continue };
            let on = self.trip.as_deref().map(|x| x.eq_ignore_ascii_case(t)).unwrap_or(false);
            let warn = self.problems.contains_key(&lower(t));
            let text = format!("{}  »  {}   ({} {})", t, trip.terminus.trim(), trip.stations.len().max(trip.stations_legacy.len()), tr("stops", "ост."));
            let r = ui.add(egui::Button::selectable(on, icons::labelled(if warn { Icon::Warning } else { Icon::Route }, &text)));
            if r.clicked() && !on {
                self.select_trip(Some(t.clone()));
            }
        }
        ui.horizontal(|ui| {
            if ui.button(icons::labelled(Icon::Add, tr("New trip", "Новый рейс"))).clicked() {
                let name = doc.timetable.add_trip(&line, &format!("{line}_{}", trips.len() + 1), Vec::new());
                self.typ_of_new(doc, &name);
                if self.part == Part::Times {
                    // (its stops are picked in the panel beside the view)
                    self.want_pick = true;
                    actions.push(Action::ClassicTrip(name.clone()));
                }
                self.select_trip(Some(name));
                self.picking = true;
            }
            let can_back = self.trip.as_ref().and_then(|t| doc.timetable.trip(t)).map(|t| t.stations.len() >= 2).unwrap_or(false);
            if ui.add_enabled(can_back, egui::Button::new(icons::labelled(Icon::Swap, tr("Make the way back", "Сделать обратный")))).on_hover_text(tr("A new trip with the same stops the other way round", "Новый рейс с теми же остановками в обратном порядке")).clicked() {
                let Some(src) = self.trip.as_ref().and_then(|t| doc.timetable.trip(t)).cloned() else { return };
                let mut stops = src.stations.clone();
                stops.reverse();
                let terminus = stops.last().map(|id| self.stop_name(&doc.timetable, *id)).unwrap_or_default();
                let name = doc.timetable.add_trip(&line, &format!("{}_back", src.name), stops);
                doc.timetable.set_on_track(&name, doc.timetable.on_track(&src.name));
                if let Some(t) = doc.timetable.trip_mut(&name) {
                    t.profiles = src.profiles.clone();
                    t.terminus = terminus;
                }
                self.select_trip(Some(name));
            }
        });
        if let Some(t) = self.trip.clone() {
            if doc.timetable.trip(&t).is_some() {
                ui.add_space(4.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.trip_panel(ui, doc, &t, self.part, toasts, actions);
                });
            } else {
                self.trip = None;
            }
        }

    }

    fn trip_panel(&mut self, ui: &mut egui::Ui, doc: &mut Document, trip: &str, part: Part, toasts: &mut Vec<crate::editor::Toast>, actions: &mut Vec<Action>) {
        let tt = &mut doc.timetable;
        ui.horizontal(|ui| {
            ui.label(tr("Trip", "Рейс"));
            let r = ui.add(egui::TextEdit::singleline(&mut self.trip_name).desired_width(140.0));
            if r.lost_focus() && self.trip_name != trip {
                match tt.rename_trip(trip, &self.trip_name) {
                    Some(n) => {
                        if let Some(k) = self.routed.remove(&lower(trip)) {
                            self.routed.insert(lower(&n), k);
                        }
                        if let Some(w) = self.ways.remove(&lower(trip)) {
                            self.ways.insert(lower(&n), w);
                        }
                        self.trip = Some(n);
                    }
                    None => {
                        toasts.push(crate::editor::Toast { text: tr("That name is taken or can't be a file name", "Это имя занято или не годится для файла").into(), at: std::time::Instant::now(), error: true });
                        self.trip_name = trip.to_string();
                    }
                }
            }
            if small_button(ui, Icon::Delete, tr("Delete the trip", "Удалить рейс")) {
                tt.delete_trip(trip);
                self.trip = None;
            }
        });
        let Some(name) = self.trip.clone() else { return };
        let Some(t) = tt.trip(&name).cloned() else { return };
        if part == Part::Times {
            self.sign_row(ui, tt, &name, &t);
        } else {
            // (folded: what is set once per trip, the map's work is below it)
            let typ = if tt.on_track(&name) { tr("type 1", "тип 1") } else { tr("type 2", "тип 2") };
            let text = format!("{}: {} · {} · {typ}", tr("Sign, line, type", "Табличка, линия, тип"), shortened(some(&t.terminus), 22), some(&t.line));
            egui::CollapsingHeader::new(text).id_salt(("tt trip fields", lower(&name))).default_open(t.line.trim().is_empty()).show(ui, |ui| {
                self.sign_row(ui, tt, &name, &t);
                self.ways_row(ui, tt, &name);
                self.typ_row(ui, tt, &name);
            });
        }
        if !t.stations_legacy.is_empty() {
            ui.label(RichText::new(tr("The stops in this trip's file can't be made out: they are kept as they are.", "Остановки в файле этого рейса не разобрать: они остаются как есть.")).color(pal().text_dim));
            return;
        }
        if part != Part::Times {
            self.track_part(ui, doc, &name, actions);
        } else if ui.button(icons::labelled(Icon::Route, tr("Stops and track (panel on the right)", "Остановки и путь (панель справа)"))).on_hover_text(tr("The stops the trip calls at and the paths it drives", "Остановки рейса и пути, по которым он едет")).clicked() {
            actions.push(Action::ClassicTrip(name.clone()));
        }
        if part != Part::Track {
            self.times_part(ui, doc, &name);
        }
    }

    /// The trip's sign and line.
    fn sign_row(&mut self, ui: &mut egui::Ui, tt: &mut Timetable, name: &str, t: &omsi_timetable::Trip) {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Destination sign", "Табличка"));
            let mut term = t.terminus.clone();
            if ui.add(egui::TextEdit::singleline(&mut term).desired_width(160.0)).changed() {
                if let Some(tm) = tt.trip_mut(name) {
                    tm.terminus = term;
                }
                tt.touch_trip(name);
            }
            ui.label(tr("Stop edits", "Правка остановок")).on_hover_text(tr("Whether adding, moving or removing stops changes the destination sign; the same for every trip, and kept when the editor is closed", "Меняют ли табличку добавление, перестановка и удаление остановок; одно для всех рейсов, сохраняется после закрытия редактора"));
            let mut follow = self.sign_follow.unwrap_or_default();
            egui::ComboBox::from_id_salt("tt sign follow").selected_text(follow.label()).show_ui(ui, |ui| {
                for v in [SignFollow::Never, SignFollow::Matching, SignFollow::Always] {
                    ui.selectable_value(&mut follow, v, v.label());
                }
            });
            if follow != self.sign_follow.unwrap_or_default() {
                self.sign_follow = Some(follow);
            }
            ui.label(tr("Line", "Линия")).on_hover_text(tr("The line number the trip shows; the line of this number lists it among its trips", "Номер линии, который показывает рейс; линия с этим номером показывает его среди своих рейсов"));
            let mut l = t.line.clone();
            if ui.add(egui::TextEdit::singleline(&mut l).desired_width(60.0)).changed() {
                if let Some(tm) = tt.trip_mut(name) {
                    tm.line = l;
                }
                tt.touch_trip(name);
            }
        });
    }

    /// What the trip drives on.
    fn ways_row(&mut self, ui: &mut egui::Ui, tt: &mut Timetable, name: &str) {
        // what it drives on: as set here, else as its way was found
        let found = self.shown.as_ref().filter(|x| x.0 == name).and_then(|x| x.3.ways);
        let ways = self.ways.get(&lower(name)).copied().or(found).unwrap_or(Ways::Road);
        ui.horizontal(|ui| {
            ui.label(tr("Drives on", "Ездит по")).on_hover_text(tr("Found from where its stops stand; set it for a tram whose stops stand by a road as well", "Определяется по тому, у чего стоят остановки; задайте сами для трамвая, если его остановки стоят и у дороги"));
            for (w, label) in [(Ways::Road, tr("Roads (bus)", "Дорогам (автобус)")), (Ways::Rail, tr("Tracks (tram, train)", "Рельсам (трамвай, поезд)"))] {
                if ui.selectable_label(ways == w, label).clicked() && ways != w {
                    self.ways.insert(lower(name), w);
                    tt.touch_route(name);
                    self.shown = None;
                }
            }
        });
    }

    /// A trip just made: of the type chosen for new ones.
    fn typ_of_new(&self, doc: &mut Document, name: &str) {
        if self.new_typ2 == Some(true) {
            doc.timetable.set_on_track(name, false);
        }
    }

    /// OMSI's type 1 or type 2: how the trip is saved, and whether new trips are too.
    fn typ_row(&mut self, ui: &mut egui::Ui, tt: &mut Timetable, name: &str) {
        let own = tt.on_track(name);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Trip is saved as", "Рейс сохраняется как"));
            for (v, label, hint) in [
                (true, tr("Type 1 (own track)", "Тип 1 (свой путь)"), tr("The trip drives exactly the paths shown here, whatever other trips do", "Рейс едет точно по показанным путям, что бы ни делали другие рейсы")),
                (false, tr("Type 2 (station links)", "Тип 2 (связи остановок)"), tr("The trip goes by the station links: one way between two stops, shared by every type 2 trip", "Рейс едет по связям остановок: один путь между двумя остановками, общий для всех рейсов типа 2")),
            ] {
                if ui.selectable_label(own == v, label).on_hover_text(hint).clicked() && own != v {
                    tt.set_on_track(name, v);
                    self.shown = None;
                }
            }
            let own = tt.on_track(name);
            let mut same = self.new_typ2.unwrap_or(false) != own;
            if ui.checkbox(&mut same, tr("New trips too", "И новые рейсы")).on_hover_text(tr("Every new trip starts with this type; kept when the editor is closed", "Каждый новый рейс начинается с этим типом; сохраняется после закрытия редактора")).changed() {
                self.new_typ2 = Some(if same { !own } else { own });
            }
        });
    }

    /// A trip's stops and its way, a page each.
    fn track_part(&mut self, ui: &mut egui::Ui, doc: &mut Document, name: &str, actions: &mut Vec<Action>) {
        let name = name.to_string();
        let tt = &mut doc.timetable;
        let Some(t) = tt.trip(&name).cloned() else { return };
        self.route_state(ui, tt, &name, &t.stations);
        ui.add_space(4.0);
        // the two pages: what a click on the map does belongs to the one open
        let paths = self.way_lanes(doc, &name).len();
        let mut page = self.page;
        ui.columns(2, |c| {
            for (ui, p, icon, text) in [
                (0, Page::Stops, Icon::Bus, format!("{} ({})", tr("Stops", "Остановки"), t.stations.len())),
                (1, Page::Track, Icon::Route, format!("{} ({paths} {})", tr("Track", "Путь"), tr("paths", "путей"))),
            ] {
                let ui = &mut c[ui];
                if ui.add_sized([ui.available_width(), 28.0], egui::Button::new(icons::labelled(icon, &text)).selected(self.page == p)).clicked() {
                    page = p;
                }
            }
        });
        self.open_page(page);
        ui.add_space(4.0);
        match self.page {
            Page::Stops => self.stops_page(ui, doc, &name, &t, actions),
            Page::Track => self.way_section(ui, doc, &name, actions),
        }
    }

    /// The stops or the track shown. What the other one's clicks on the map did ends.
    fn open_page(&mut self, page: Page) {
        if self.page != page {
            self.stop_picking();
            self.page = page;
        }
    }

    /// How high a list may be that ends the panel: down to its end, never too low to use.
    fn room_left(&self, ui: &egui::Ui) -> f32 {
        self.room.map_or(320.0, |(top, high)| (high - (ui.cursor().top() - top)).max(180.0))
    }

    /// The trip's stops: picked on the map or added above them, then the list.
    fn stops_page(&mut self, ui: &mut egui::Ui, doc: &mut Document, name: &str, t: &omsi_timetable::Trip, actions: &mut Vec<Action>) {
        let name = name.to_string();
        let mut add = None;
        ui.horizontal_wrapped(|ui| {
            let label = if self.picking { tr("Done picking", "Готово") } else { tr("Pick stops on the map", "Выбрать на карте") };
            if ui.add(egui::Button::selectable(self.picking, icons::labelled(Icon::Select, label))).on_hover_text(tr("Click the stops in the view one after the other, in the order the bus calls at them", "Кликайте остановки в окне карты одну за другой, в том порядке, в каком их проезжает автобус")).clicked() {
                self.picking = !self.picking;
                if self.way_edit {
                    self.edit_paths(false);
                }
            }
            egui::ComboBox::from_id_salt("tt add stop").selected_text(tr("Add stop…", "Добавить…")).width(150.0).height(320.0).show_ui(ui, |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.stop_filter).hint_text(tr("Search", "Поиск")).desired_width(170.0));
                let f = self.stop_filter.to_lowercase();
                for s in self.stops.iter().filter(|s| f.is_empty() || s.name.to_lowercase().contains(&f)) {
                    let told = self.told_whole(s, &t.line).join(" · ");
                    let told = if told.is_empty() { told } else { format!("  ·  {told}") };
                    if ui.selectable_label(false, format!("{}  ·  {}{told}", s.name, s.id)).clicked() {
                        add = Some(s.id);
                    }
                }
            });
        });
        if self.picking {
            ui.label(RichText::new(tr("Click stops on the map (they are marked orange)…", "Кликайте остановки на карте (отмечены оранжевым)…")).color(pal().accent));
        }
        self.label_switches(ui);
        ui.separator();
        // the stops, all there is room for
        let mut order = egui::ScrollArea::vertical().id_salt(("tt stop list", lower(&name))).max_height(self.room_left(ui)).auto_shrink([false, true]).show(ui, |ui| self.stop_rows(ui, doc, &name, actions)).inner;
        if let Some(id) = add {
            order.get_or_insert_with(|| stoplist::Order::of(&t.stations)).push(id);
        }
        let tt = &mut doc.timetable;
        if let Some(order) = order {
            let stations = order.stations.clone();
            let terminus = stations.last().map(|id| self.stop_name(tt, *id));
            let Some(tm) = tt.trip_mut(&name) else { return };
            // (the sign follows the last stop while it showed the last stop's name, unless
            // it is set never to change)
            if let Some(term) = terminus {
                let old_last = t.stations.last().map(|id| self.stop_name_raw(id));
                if self.sign_follow.unwrap_or_default().takes(&tm.terminus, old_last.as_deref(), false) {
                    tm.terminus = term;
                }
            }
            // (times fixed at a stop stay with it where it moved to; a stop taken out
            // takes its time along, and the last stop keeps none but the trip's time)
            let old = std::mem::replace(&mut tm.stations, stations.clone());
            let n = stations.len();
            let remap = |list: &mut Vec<(i32, f32)>| {
                *list = list.iter().filter_map(|&(i, m)| order.now(i as usize).filter(|k| k + 1 < n).map(|k| (k as i32, m))).collect();
                list.sort_by_key(|x| x.0);
            };
            // (how a station is served stays with it too; a stop put in is served as its kind says)
            let kinds: Vec<(i32, i32)> = tm.profiles.first().map(|p| p.other_stopping.clone()).unwrap_or_default();
            for p in &mut tm.profiles {
                remap(&mut p.man_dep_time);
                p.man_arr_time.retain(|x| x.0 as usize + 1 != old.len());
                remap(&mut p.man_arr_time);
                p.other_stopping = stations
                    .iter()
                    .enumerate()
                    .filter_map(|(k, id)| {
                        let v = order.from[k].and_then(|i| kinds.iter().find(|x| x.0 as usize == i)).map(|x| x.1).or_else(|| order.from[k].is_none().then(|| self.stops.iter().find(|s| s.id == *id).map(|s| s.kind.serve())).flatten().filter(|v| *v != 0))?;
                        Some((k as i32, v))
                    })
                    .collect();
            }
            tt.touch_route(&name);
        }

    }

    /// Whether the trip has a way, and what is wrong with it.
    fn route_state(&self, ui: &mut egui::Ui, tt: &Timetable, name: &str, stations: &[i64]) {
        let shown = self.shown.as_ref().filter(|(n, s, _, _)| n == name && s == stations).map(|x| x.3.clone());
        let shown = shown.as_ref();
        match shown {
            _ if stations.len() < 2 => {
                ui.label(RichText::new(tr("Add two stops or more: the way between them is found along the roads.", "Добавьте две остановки или больше: путь между ними найдётся по дорогам.")).color(pal().text_dim));
            }
            None => {
                ui.label(RichText::new(tr("Finding the way…", "Ищем путь…")).color(pal().text_dim));
            }
            Some(r) if r.ok() => {
                let along = if r.ways == Some(Ways::Rail) { tr("km along the tracks (blue in the view)", "км по рельсам (синим на карте)") } else { tr("km along the roads (blue in the view)", "км по дорогам (синим на карте)") };
                let what = if r.by_hand { tr("Way picked by hand:", "Путь выбран вручную:") } else if tt.on_own_track(name) { tr("Its own track:", "Свой путь:") } else { tr("Route found:", "Путь найден:") };
                ui.label(RichText::new(format!("{} {:.2} {}", what, r.length() / 1000.0, along)).color(pal().ok));
                for &leg in &r.against {
                    let name_of = |i: usize| stations.get(i).map(|id| self.stop_name(tt, *id)).unwrap_or_default();
                    let text = format!("«{}» – «{}»: {}", name_of(leg), name_of(leg + 1), tr("the way drives a one-way lane against its direction; is a path drawn the wrong way round?", "путь идёт по односторонней полосе против её направления; может, путь нарисован не в ту сторону?"));
                    ui.label(coloured(icons::labelled(Icon::Warning, &text), pal().warn));
                }
            }
            Some(r) => {
                // (many of them scroll: the buttons stay in sight)
                egui::ScrollArea::vertical().id_salt("tt way problems").max_height(MESSAGES).auto_shrink([false, true]).show(ui, |ui| {
                let rail = r.ways == Some(Ways::Rail);
                for p in &r.problems {
                    let name_of = |i: usize| stations.get(i).map(|id| self.stop_name(tt, *id)).unwrap_or_default();
                    let text = match p {
                        Problem::NoObject(i) => format!("{} «{}» {}", tr("Stop", "Остановка"), name_of(*i), tr("is not on the map", "нет на карте")),
                        Problem::OffWay(i) => format!("«{}»: {}", name_of(*i), tr("the paths picked do not pass this stop", "выбранные пути не проходят у этой остановки")),
                        Problem::NoRoad(i) if rail => format!("«{}»: {}", name_of(*i), tr("no track within 15 m", "в 15 м нет рельсов")),
                        Problem::NoRoad(i) => format!("«{}»: {}", name_of(*i), tr("no road with car lanes within 15 m", "в 15 м нет дороги с полосами для машин")),
                        Problem::NoWay(i) if rail => format!("{} «{}» – «{}»: {}", tr("No way", "Нет пути"), name_of(*i), name_of(*i + 1), tr("the tracks are not joined, or run the other way (see View > AI lanes)", "рельсы не соединены или идут в другую сторону (Вид > Полосы ИИ)")),
                        Problem::NoWay(i) => format!("{} «{}» – «{}»: {}", tr("No way", "Нет пути"), name_of(*i), name_of(*i + 1), tr("the roads are not joined, or run the other way (see View > AI lanes)", "дороги не соединены или идут в другую сторону (Вид > Полосы ИИ)")),
                    };
                    ui.label(coloured(icons::labelled(Icon::Warning, &text), pal().warn)).on_hover_text(tr("The trip is saved, but its way is not until this is mended", "Рейс сохранится, а его путь: когда это будет исправлено"));
                }
                });
            }
        }
        if self.problems.contains_key(&lower(name)) && tt.on_track(name) && tt.trip(name).is_some_and(|t| t.stations.len() >= 2) {
            ui.label(RichText::new(tr("No complete way through the stops yet: saved now, the game has no route for this trip.", "Полного пути через остановки пока нет: если сохранить сейчас, у рейса в игре не будет маршрута.")).color(pal().warn));
        }
    }

    /// A trip's times, and how its stops are served.
    fn times_part(&mut self, ui: &mut egui::Ui, doc: &mut Document, name: &str) {
        let name = name.to_string();
        let Some(stations) = doc.timetable.trip(&name).map(|t| t.stations.clone()) else { return };
        let shown = self.shown.as_ref().filter(|(n, s, _, _)| n == &name && s == &stations).map(|x| x.3.clone());
        let shown = shown.as_ref();
        let legs: Vec<f64> = match shown.filter(|r| r.ok() && r.legs.len() + 1 == stations.len()) {
            Some(r) => r.legs.clone(),
            None => stations.windows(2).map(|w| doc.timetable.links.iter().find(|l| l.from_id == w[0] && l.to_id == w[1]).map(|l| l.length).unwrap_or(0.0)).collect(),
        };
        let route = shown.filter(|r| r.ok()).cloned();
        self.times_section(ui, &mut doc.timetable, &name, &stations, &legs, route.as_ref());
        self.serve_section(ui, &mut doc.timetable, &name, &stations);
    }

    /// Which vehicles drive the line (`car_use/*.ocu`): for a span of dates the types its tours
    /// are given (only these, or these with a chance), and a fleet number fixed for a tour.
    fn vehicles_panel(&mut self, ui: &mut egui::Ui, doc: &mut Document, line: &str) {
        use crate::timetable::caruse::{date, TypeMode};
        ui.label(RichText::new(tr("The AI buses of this line's tours are taken from the depot group; here the vehicles can be limited by date: only some types, mostly some types, or a fleet number for one tour. A line with nothing here takes any vehicle of the group.", "ИИ-автобусы выходов этой линии берутся из группы депо; здесь транспорт можно ограничить по датам: только некоторые типы, преимущественно некоторые типы или парковый номер для одного выхода. Линия без записей берёт любой транспорт группы.")).small().color(pal().text_dim));
        if let Some(roots) = &self.roots {
            self.fleet = crate::traffic::catalogue::shared(roots);
            if self.fleet.is_none() {
                crate::traffic::catalogue::waiting(ui);
            }
        }
        let tours: Vec<String> = doc.timetable.lines.iter().find(|l| l.name == line).map(|l| l.tours.iter().map(|t| t.number.clone()).collect()).unwrap_or_default();
        let mut remove = None;
        let mut changed: Vec<String> = Vec::new();
        let n = doc.timetable.car_use.len();
        for i in 0..n {
            if !doc.timetable.car_use[i].use_.line.trim().eq_ignore_ascii_case(line.trim()) {
                continue;
            }
            let mut c = doc.timetable.car_use[i].clone();
            ui.add_space(4.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    crate::ui::long_label(ui, &c.file, egui::TextStyle::Body, ui.visuals().text_color());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if small_button(ui, Icon::Delete, tr("Delete this assignment", "Удалить это назначение")) {
                            remove = Some(i);
                        }
                    });
                });
                // the dates
                ui.horizontal(|ui| {
                    ui.label(tr("From", "С"));
                    let mut a = (c.use_.valid.0 / 10_000, c.use_.valid.0 / 100 % 100, c.use_.valid.0 % 100);
                    ui.add(egui::DragValue::new(&mut a.2).range(1..=31));
                    ui.add(egui::DragValue::new(&mut a.1).range(1..=12));
                    ui.add(egui::DragValue::new(&mut a.0).range(1900..=2100));
                    c.use_.valid.0 = date(a.0, a.1, a.2);
                    ui.label(tr("to", "по"));
                    let mut b = (c.use_.valid.1 / 10_000, c.use_.valid.1 / 100 % 100, c.use_.valid.1 % 100);
                    ui.add(egui::DragValue::new(&mut b.2).range(1..=31));
                    ui.add(egui::DragValue::new(&mut b.1).range(1..=12));
                    ui.add(egui::DragValue::new(&mut b.0).range(1900..=2100));
                    c.use_.valid.1 = date(b.0, b.1, b.2);
                    ui.label(RichText::new(tr("(day, month, year)", "(день, месяц, год)")).small().color(pal().text_dim));
                });
                if c.use_.valid.0 > c.use_.valid.1 {
                    ui.label(RichText::new(tr("It ends before it starts: the game ignores it", "Оно кончается раньше начала: игра его игнорирует")).small().color(pal().warn));
                }
                // the types
                let mut mode = c.mode();
                let mut types = c.types();
                let mut chance = c.use_.types_prefered.as_ref().map(|t| t.0).unwrap_or(0.9);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut mode, TypeMode::Only, tr("Only these types", "Только эти типы"));
                    ui.selectable_value(&mut mode, TypeMode::Preferred, tr("Mostly these types", "Преимущественно эти типы"));
                });
                if mode == TypeMode::Preferred {
                    ui.add(egui::Slider::new(&mut chance, 0.0..=1.0).text(tr("share of the tours", "доля выходов")).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)));
                }
                let mut drop = None;
                for (k, t) in types.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let name = self.fleet.as_ref().map(|f| f.name_of(t).to_string()).unwrap_or_else(|| t.clone());
                        ui.add(egui::Label::new(name).truncate()).on_hover_text(t);
                        if small_button(ui, Icon::Delete, tr("Take out", "Убрать")) {
                            drop = Some(k);
                        }
                    });
                }
                if let Some(k) = drop {
                    types.remove(k);
                }
                let mut add = None;
                if let Some(f) = &self.fleet {
                    egui::ComboBox::from_id_salt(("car use add", i)).selected_text(tr("Add a vehicle…", "Добавить транспорт…")).width(240.0).height(320.0).show_ui(ui, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.vehicle_filter).hint_text(tr("Search", "Поиск")).desired_width(220.0));
                        let q = self.vehicle_filter.to_lowercase();
                        for v in f.vehicles.iter().filter(|v| q.is_empty() || v.name.to_lowercase().contains(&q) || v.rel.to_lowercase().contains(&q)).take(200) {
                            if ui.selectable_label(false, &v.name).on_hover_text(&v.rel).clicked() {
                                add = Some(v.rel.clone());
                            }
                        }
                    });
                }
                if let Some(v) = add {
                    if !types.iter().any(|t| t.eq_ignore_ascii_case(&v)) {
                        types.push(v);
                    }
                }
                c.set_types(mode, types, chance);
                // the fleet numbers of single tours
                ui.add_space(2.0);
                ui.label(RichText::new(tr("Fleet numbers of single tours", "Парковые номера отдельных выходов")).small().color(pal().text_dim));
                let mut drop = None;
                for (k, (num, tour)) in c.use_.number_tour.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(num).desired_width(60.0));
                        ui.label(crate::icons::Icon::ChevronRight.text(14.0));
                        egui::ComboBox::from_id_salt(("car use tour", i, k)).selected_text(tour.as_str()).width(110.0).show_ui(ui, |ui| {
                            for t in &tours {
                                ui.selectable_value(tour, t.clone(), t);
                            }
                        });
                        if small_button(ui, Icon::Delete, tr("Take out", "Убрать")) {
                            drop = Some(k);
                        }
                    });
                }
                if let Some(k) = drop {
                    c.use_.number_tour.remove(k);
                }
                if !tours.is_empty() && ui.small_button(icons::labelled(Icon::Add, tr("A fleet number for a tour", "Парковый номер для выхода"))).clicked() {
                    c.use_.number_tour.push((String::new(), tours[0].clone()));
                }
            });
            if c != doc.timetable.car_use[i] {
                changed.push(c.file.clone());
                doc.timetable.car_use[i] = c;
            }
        }
        for f in changed {
            doc.timetable.touch_car_use(&f);
        }
        if let Some(i) = remove {
            doc.timetable.remove_car_use(i);
        }
        if ui.button(icons::labelled(Icon::Add, tr("A vehicle assignment", "Назначение транспорта"))).clicked() {
            doc.timetable.add_car_use(line);
        }
    }

    /// The stop's name on the map (without the timetable's).
    fn stop_name_raw(&self, id: &i64) -> String {
        self.stops.iter().find(|s| s.id == *id).map(|s| s.name.trim().to_string()).unwrap_or_default()
    }

    /// The public and school holidays (`Holidays.txt`): a tour's Holidays box and its
    /// school day / school holiday choice look them up.
    fn holidays_panel(&mut self, ui: &mut egui::Ui, tt: &mut Timetable) {
        let before = tt.calendar.clone();
        egui::CollapsingHeader::new(icons::labelled(Icon::Schedule, tr("Holidays and school holidays", "Праздники и каникулы"))).id_salt("tt holidays").default_open(self.holidays_open).show(ui, |ui| {
            let c = &mut tt.calendar;
            let mut years: Vec<i32> = c.ranges.iter().map(|r| r.start / 10_000).chain(c.holidays.iter().map(|h| h.date / 10_000)).collect();
            years.sort();
            years.dedup();
            if self.holiday_year == 0 {
                let now = crate::doc::today_code() / 10_000;
                self.holiday_year = years.iter().copied().find(|y| *y == now).or(years.last().copied()).unwrap_or(now);
            }
            let y = &mut self.holiday_year;
            ui.label(RichText::new(tr("On a public holiday only the tours with Holidays ticked run; school holidays pick the tours for school holidays or school days.", "В праздник ходят только выходы с отметкой «Праздники»; каникулы выбирают выходы для каникул или учебных дней.")).small().color(pal().text_dim));
            ui.horizontal(|ui| {
                ui.label(tr("Year", "Год"));
                ui.add(egui::DragValue::new(y).range(1900..=2200));
                let cur = *y;
                for k in years.iter().filter(|k| **k != cur).take(8) {
                    if ui.small_button(k.to_string()).clicked() {
                        *y = *k;
                    }
                }
            });
            let year = *y;
            let date_edit = |ui: &mut egui::Ui, d: &mut i32| -> bool {
                let (mut yy, mut mm, mut dd) = (*d / 10_000, *d / 100 % 100, *d % 100);
                let mut ch = false;
                ui.spacing_mut().item_spacing.x = 2.0;
                ch |= ui.add(egui::DragValue::new(&mut dd).range(1..=31).custom_formatter(|v, _| format!("{:02}", v as i32))).changed();
                ui.label(".");
                ch |= ui.add(egui::DragValue::new(&mut mm).range(1..=12).custom_formatter(|v, _| format!("{:02}", v as i32))).changed();
                ui.label(".");
                ch |= ui.add(egui::DragValue::new(&mut yy).range(1900..=2200)).changed();
                ui.spacing_mut().item_spacing.x = 8.0;
                if ch {
                    *d = yy * 10_000 + mm * 100 + dd;
                }
                ch
            };
            ui.label(RichText::new(tr("Public holidays", "Праздники")).strong());
            let mut remove = None;
            egui::Grid::new("tt public holidays").num_columns(3).spacing(Vec2::new(8.0, 3.0)).show(ui, |ui| {
                for (i, h) in c.holidays.iter_mut().enumerate().filter(|(_, h)| h.date / 10_000 == year) {
                    ui.horizontal(|ui| {
                        date_edit(ui, &mut h.date);
                    });
                    ui.add_sized([160.0, 20.0], egui::TextEdit::singleline(&mut h.name));
                    if small_button(ui, Icon::Delete, tr("Take out", "Убрать")) {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
            if let Some(i) = remove {
                c.holidays.remove(i);
            }
            if ui.button(icons::labelled(Icon::Add, tr("Holiday", "Праздник"))).clicked() {
                c.holidays.push(omsi_map::Holiday { date: year * 10_000 + 101, name: tr("Holiday", "Праздник").into() });
            }
            ui.add_space(4.0);
            ui.label(RichText::new(tr("School holidays", "Каникулы")).strong());
            let mut remove = None;
            egui::Grid::new("tt school holidays").num_columns(4).spacing(Vec2::new(8.0, 3.0)).show(ui, |ui| {
                for (i, r) in c.ranges.iter_mut().enumerate().filter(|(_, r)| r.start / 10_000 == year) {
                    ui.horizontal(|ui| {
                        date_edit(ui, &mut r.start);
                        ui.label("–");
                        date_edit(ui, &mut r.end);
                    });
                    ui.add_sized([120.0, 20.0], egui::TextEdit::singleline(&mut r.name));
                    if small_button(ui, Icon::Delete, tr("Take out", "Убрать")) {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
            if let Some(i) = remove {
                c.ranges.remove(i);
            }
            ui.horizontal(|ui| {
                if ui.button(icons::labelled(Icon::Add, tr("School holidays", "Каникулы"))).clicked() {
                    c.ranges.push(omsi_map::HolidayRange { start: year * 10_000 + 720, end: year * 10_000 + 831, name: tr("Summer", "Лето").into() });
                }
                if ui.button(icons::labelled(Icon::Copy, &format!("{} {}", tr("Copy to", "Копировать в"), year + 1))).on_hover_text(tr("The same days a year later (feasts that move, like Easter, are to be set by hand)", "Те же дни годом позже (переходящие, как Пасха, поправьте вручную)")).clicked() {
                    let next = |d: i32| d + 10_000;
                    let add_h: Vec<_> = c.holidays.iter().filter(|h| h.date / 10_000 == year && !c.holidays.iter().any(|x| x.date == next(h.date))).map(|h| omsi_map::Holiday { date: next(h.date), name: h.name.clone() }).collect();
                    let add_r: Vec<_> = c.ranges.iter().filter(|r| r.start / 10_000 == year && !c.ranges.iter().any(|x| x.start == next(r.start))).map(|r| omsi_map::HolidayRange { start: next(r.start), end: next(r.end), name: r.name.clone() }).collect();
                    c.holidays.extend(add_h);
                    c.ranges.extend(add_r);
                    self.holiday_year = year + 1;
                }
            });
        });
        if tt.calendar != before {
            tt.touch_calendar();
        }
    }

    fn tours_panel(&mut self, ui: &mut egui::Ui, doc: &mut Document, li: usize, trips: &[String]) {
        let depots: Vec<String> = doc.traffic.depots().map(|d| d.name.clone()).collect();
        if depots.is_empty() {
            ui.label(RichText::new(tr("The map has no depot (ailists.cfg): only you drive these tours, no AI buses.", "У карты нет депо (ailists.cfg): по выходам ездите только вы, автобусов ИИ не будет.")).small().color(pal().warn));
            if self.files.exists(crate::traffic::DEPOT_BUS) && ui.button(icons::labelled(Icon::Bus, tr("Add a depot with OMSI 2's MAN buses", "Добавить депо с автобусами MAN из OMSI 2"))).on_hover_text(tr("Its buses run the tours (Map > Traffic and AI shows it)", "Его автобусы ездят по выходам (Карта > Трафик и ИИ)")).clicked() {
                add_depot(doc);
            }
        }
        let tt = &mut doc.timetable;
        let line = tt.lines[li].name.clone();
        let n = tt.lines[li].tours.len();
        ui.horizontal_wrapped(|ui| {
            for i in 0..n {
                let t = &tt.lines[li].tours[i];
                let text = format!("{} {}", tr("Tour", "Выход"), t.number);
                if ui.add(egui::Button::selectable(self.tour == Some(i), text)).clicked() {
                    self.tour = Some(i);
                }
            }
            if ui.button(icons::labelled(Icon::Add, tr("New tour", "Новый выход"))).clicked() {
                let number = tt.lines[li].tours.iter().filter_map(|t| t.number.trim().parse::<i64>().ok()).max().unwrap_or(0) + 1;
                tt.lines[li].tours.push(Tour { number: number.to_string(), ai_group: depots.first().cloned().unwrap_or_default(), extra: ALL_DAYS.to_string(), trips: Vec::new() });
                self.tour = Some(n);
                tt.touch_line(&line);
            }
        });
        let Some(ti) = self.tour.filter(|i| *i < n) else {
            if n > 0 {
                ui.label(RichText::new(tr("Pick a tour to see its departures.", "Выберите выход, чтобы увидеть отправления.")).color(pal().text_dim));
            }
            return;
        };
        if trips.is_empty() {
            ui.label(RichText::new(tr("Make a trip first.", "Сначала создайте рейс.")).color(pal().warn));
            return;
        }
        // trip times, for the arrivals and the next departure
        let times: HashMap<String, f32> = trips.iter().filter_map(|t| tt.trip(t).map(|x| (lower(t), minutes(x)))).collect();
        // (every trip's profiles: a departure can run any trip of the map, to any of its profiles)
        let profiles: HashMap<String, Vec<(String, f32)>> = tt.trips.iter().map(|t| (lower(&t.name), t.profiles.iter().map(|p| (p.name.trim().to_string(), if p.factor > 0.0 { p.factor } else { 10.0 })).collect())).collect();
        let others: Vec<String> = {
            let mut v: Vec<String> = tt.trips.iter().map(|t| t.name.clone()).filter(|n| !trips.iter().any(|x| x.eq_ignore_ascii_case(n))).collect();
            v.sort_by_key(|n| n.to_lowercase());
            v
        };
        let mut changed = false;
        let mut resort = false;
        let mut delete_tour = false;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let tour = &mut tt.lines[li].tours[ti];
            ui.horizontal(|ui| {
                ui.label(tr("Number", "Номер"));
                changed |= ui.add(egui::TextEdit::singleline(&mut tour.number).desired_width(50.0)).changed();
                ui.label(tr("Buses from", "Автобусы из"));
                egui::ComboBox::from_id_salt("tt depot").selected_text(if tour.ai_group.is_empty() { tr("(none)", "(нет)").to_string() } else { tour.ai_group.clone() }).show_ui(ui, |ui| {
                    for d in &depots {
                        changed |= ui.selectable_value(&mut tour.ai_group, d.clone(), d).changed();
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if small_button(ui, Icon::Delete, tr("Delete the tour", "Удалить выход")) {
                        delete_tour = true;
                    }
                });
            });
            // the days
            let mut mask = tour.extra.trim().parse::<i32>().unwrap_or(ALL_DAYS);
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Runs on", "Дни"));
                let days = [tr("Mo", "Пн"), tr("Tu", "Вт"), tr("We", "Ср"), tr("Th", "Чт"), tr("Fr", "Пт"), tr("Sa", "Сб"), tr("Su", "Вс"), tr("Holidays", "Праздники")];
                for (b, d) in days.iter().enumerate() {
                    if check(ui, mask & (1 << b) != 0, d) {
                        mask ^= 1 << b;
                    }
                }
                ui.menu_button("…", |ui| {
                    if ui.button(tr("Every day", "Каждый день")).clicked() {
                        mask = ALL_DAYS;
                    }
                    if ui.button(tr("Monday to Friday", "Пн–Пт")).clicked() {
                        mask = 0x1f | 0x300;
                    }
                    if ui.button(tr("Weekends and holidays", "Выходные и праздники")).clicked() {
                        mask = 0x60 | 0x80 | 0x300;
                    }
                    ui.separator();
                    if check(ui, mask & 0x100 != 0, tr("In the school holidays", "В каникулы")) {
                        mask ^= 0x100;
                    }
                    if check(ui, mask & 0x200 != 0, tr("On school days", "В учебные дни")) {
                        mask ^= 0x200;
                    }
                });
            });
            if mask & 0x300 == 0 {
                // (a tour needs school days or holidays, or it never runs)
                mask |= 0x300;
            }
            if mask.to_string() != tour.extra.trim() {
                tour.extra = mask.to_string();
                changed = true;
            }

            ui.horizontal(|ui| {
                if ui.button(icons::labelled(Icon::Add, tr("Next departure", "Следующее отправление"))).on_hover_text(tr("The next trip of the line, when the bus is back and has had its break", "Следующий рейс линии, когда автобус вернулся и отстоял перерыв")).clicked() {
                    let (trip, dep) = match tour.trips.last() {
                        Some(last) => {
                            let k = trips.iter().position(|t| t.eq_ignore_ascii_case(&last.trip)).unwrap_or(0);
                            (trips[(k + 1) % trips.len()].clone(), last.departure + profiles.get(&lower(&last.trip)).and_then(|p| p.get(last.profile.max(0) as usize).or(p.first())).map(|p| p.1).unwrap_or(10.0) + self.layover as f32)
                        }
                        None => (trips[0].clone(), (self.fill_from.0 * 60 + self.fill_from.1) as f32),
                    };
                    tour.trips.push(TourTrip { trip, profile: 0, departure: dep });
                    resort = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Fill from", "Заполнить с"));
                time_edit(ui, &mut self.fill_from);
                ui.label(tr("to", "до"));
                time_edit(ui, &mut self.fill_to);
                ui.label(tr("break", "перерыв"));
                ui.add(egui::DragValue::new(&mut self.layover).range(0..=120).suffix(tr(" min", " мин")));
                if ui.button(icons::labelled(Icon::Schedule, tr("Fill", "Заполнить"))).on_hover_text(tr("Replace the tour's departures: the line's trips one after the other, a break after each", "Заменить отправления выхода: рейсы линии друг за другом, перерыв после каждого")).clicked() {
                    let from = (self.fill_from.0 * 60 + self.fill_from.1) as f32;
                    let to = (self.fill_to.0 * 60 + self.fill_to.1) as f32;
                    tour.trips.clear();
                    let mut dep = from;
                    let mut k = 0;
                    while dep <= to && tour.trips.len() < 500 {
                        let t = &trips[k % trips.len()];
                        tour.trips.push(TourTrip { trip: t.clone(), profile: 0, departure: dep });
                        dep += times.get(&lower(t)).copied().unwrap_or(10.0).max(1.0) + self.layover as f32;
                        k += 1;
                    }
                    resort = true;
                }
            });

            // the departures
            ui.add_space(4.0);
            let mut remove = None;
            let count = tour.trips.len();
            if count == 0 {
                ui.label(RichText::new(tr("No departures yet: add them above.", "Отправлений пока нет: добавьте их выше.")).color(pal().text_dim));
            }
            egui::Grid::new("tt deps").num_columns(5).spacing(Vec2::new(8.0, 3.0)).show(ui, |ui| {
                for k in 0..count {
                    let tr_ = &mut tour.trips[k];
                    let mut h = (tr_.departure / 60.0).floor() as i32;
                    let mut m = (tr_.departure - h as f32 * 60.0).round() as i32;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let a = ui.add(egui::DragValue::new(&mut h).range(0..=47).custom_formatter(|v, _| format!("{:02}", v as i32)));
                        ui.label(":");
                        let b = ui.add(egui::DragValue::new(&mut m).range(-1..=60).custom_formatter(|v, _| format!("{:02}", v as i32)));
                        if a.changed() || b.changed() {
                            let mins = (h * 60 + m).clamp(0, 47 * 60 + 59);
                            tr_.departure = mins as f32;
                            changed = true;
                        }
                    });
                    egui::ComboBox::from_id_salt(("tt dep trip", k)).selected_text(tr_.trip.clone()).width(160.0).height(360.0).show_ui(ui, |ui| {
                        for t in trips {
                            changed |= ui.selectable_value(&mut tr_.trip, t.clone(), t).changed();
                        }
                        if !others.is_empty() {
                            ui.separator();
                            ui.label(RichText::new(tr("Other trips", "Другие рейсы")).small().color(pal().text_dim));
                            for t in &others {
                                changed |= ui.selectable_value(&mut tr_.trip, t.clone(), t).changed();
                            }
                        }
                    });
                    // the profile it runs to
                    let ps = profiles.get(&lower(&tr_.trip)).cloned().unwrap_or_default();
                    if ps.len() > 1 {
                        let cur = (tr_.profile.max(0) as usize).min(ps.len() - 1);
                        egui::ComboBox::from_id_salt(("tt dep profile", k)).selected_text(ps[cur].0.clone()).width(90.0).show_ui(ui, |ui| {
                            for (i, (n, m)) in ps.iter().enumerate() {
                                if ui.selectable_label(i == cur, format!("{n} · {}", mmss(*m))).clicked() && i as i32 != tr_.profile {
                                    tr_.profile = i as i32;
                                    changed = true;
                                }
                            }
                        })
                        .response
                        .on_hover_text(tr("The time profile this departure runs to", "Профиль времени этого отправления"));
                    } else {
                        ui.label("");
                    }
                    let arrive = ps.get(tr_.profile.max(0) as usize).or(ps.first()).map(|p| p.1).unwrap_or(0.0);
                    ui.label(RichText::new(format!("» {}", clock(tr_.departure + arrive))).color(pal().text_dim));
                    if small_button(ui, Icon::Delete, tr("Delete the departure", "Удалить отправление")) {
                        remove = Some(k);
                    }
                    ui.end_row();
                }
            });
            if let Some(k) = remove {
                tour.trips.remove(k);
                changed = true;
            }
        });
        if delete_tour {
            tt.lines[li].tours.remove(ti);
            self.tour = None;
            changed = true;
        }
        if resort {
            // (only when departures are added: rows being edited stay where they are)
            if let Some(t) = tt.lines[li].tours.get_mut(ti) {
                t.trips.sort_by(|a, b| a.departure.total_cmp(&b.departure));
            }
        }
        if changed || resort {
            tt.touch_line(&line);
        }
    }
}

/// The name of the depot group openMapper adds.
const DEPOT: &str = "openMapper";

/// A depot for a map without one, and the tours without buses take theirs from it. Its
/// buses get the map's own depot file, made from the lines, where there are trips (else
/// Grundorf's: its destinations are not the map's).
pub(crate) fn add_depot(doc: &mut Document) {
    let name = doc.traffic.unique_name(DEPOT);
    let mut group = crate::traffic::stock_depot(&name);
    if doc.timetable.trips.iter().any(|t| t.stations.len() >= 2) {
        group.hof = Some(crate::ui_hof::make_named(doc, ""));
    }
    doc.traffic.groups.push(group);
    doc.traffic.touch(crate::traffic::File::AiLists);
    let tt = &mut doc.timetable;
    let mut touched = Vec::new();
    for l in &mut tt.lines {
        for t in l.tours.iter_mut().filter(|t| t.ai_group.trim().is_empty()) {
            t.ai_group = name.clone();
            touched.push(l.name.clone());
        }
    }
    for l in touched {
        tt.touch_line(&l);
    }
    tt.mark();
}

/// Minutes as m:ss.
fn mmss(m: f32) -> String {
    let s = (m * 60.0).round().max(0.0) as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn time_edit(ui: &mut egui::Ui, t: &mut (u32, u32)) {
    ui.spacing_mut().item_spacing.x = 2.0;
    ui.add(egui::DragValue::new(&mut t.0).range(0..=47).custom_formatter(|v, _| format!("{:02}", v as i32)));
    ui.label(":");
    ui.add(egui::DragValue::new(&mut t.1).range(0..=59).custom_formatter(|v, _| format!("{:02}", v as i32)));
    ui.spacing_mut().item_spacing.x = 8.0;
}

#[cfg(test)]
mod sign_tests {
    use super::SignFollow::*;

    #[test]
    fn the_sign_changes_as_set() {
        for picked in [true, false] {
            assert!(!Never.takes("", None, picked));
            assert!(!Never.takes("Mitte", Some("Mitte"), picked));
            assert!(Matching.takes("", None, picked));
            assert!(Matching.takes("Mitte ", Some("Mitte"), picked));
            assert!(!Matching.takes("Depot", Some("Mitte"), picked));
        }
        assert!(Always.takes("Depot", Some("Mitte"), true));
        assert!(!Always.takes("Depot", Some("Mitte"), false));
    }
}
