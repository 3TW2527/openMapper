//! The map's timetable (`TTData`): bus stops, station links, trips, tracks and lines, read
//! with openOMSI's own `omsi-timetable` and written back in OMSI 2's formats.
//!
//! Only what was changed is written: a stock map's files stay as they are until a line,
//! trip or tour of it is edited.

pub mod caruse;
pub mod estimate;
pub mod kept;
pub mod network;
pub mod placed;
pub mod profile;
pub mod route;
pub mod retime;
pub mod steer;
pub mod via;
pub mod way;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use omsi_timetable::{BusStopEntry, Line, StnLink, StnLinkEntry, TimetableData, Track, TrackEntry, Trip};

use crate::doc::safe::Op;
use crate::doc::{Document, TileKey};

/// Days a tour runs on: bits 0-6 Monday…Sunday, 7 public holidays, 8 school holidays,
/// 9 school days. 1023: every day.
pub const ALL_DAYS: i32 = 1023;

#[derive(Debug, Clone, Default)]
pub struct Timetable {
    pub stops: Vec<BusStopEntry>,
    pub links: Vec<StnLink>,
    pub trips: Vec<Trip>,
    pub tracks: Vec<Track>,
    pub lines: Vec<Line>,
    /// The tiles in the order the files' tile indices count them (global.cfg's `[map]` list
    /// when they were read or last written).
    pub order: Vec<TileKey>,
    /// Changed since read or saved.
    pub dirty: bool,
    /// Counts each change, so a save that is still writing can tell a later edit from the one it copied.
    pub edit: u64,
    /// Files to write (lower-case names) and to take away on the next save.
    changed: BTreeSet<String>,
    removed: BTreeSet<String>,
    /// The stop list and the station links are written again.
    stops_changed: bool,
    links_changed: bool,
    /// Trips whose route is to be found again (their stops changed).
    pub reroute: BTreeSet<String>,
    /// Public holidays and school holidays (`Holidays.txt`): which tours run on a day.
    pub calendar: omsi_map::Calendar,
    calendar_changed: bool,
    /// Which vehicles drive the lines (`car_use/*.ocu`), and the files to write and take away.
    pub car_use: Vec<caruse::CarUseFile>,
    car_changed: BTreeSet<String>,
    car_removed: BTreeSet<String>,
    /// Tracks whose paths were picked by hand (lower-case names): the way of their trips is kept as it is
    /// when their stops change, not found again. Their `.ttr` says so in a line the game
    /// passes over ([`BY_HAND`]).
    hand: BTreeSet<String>,
    /// Where the stops of the trips made here lie on their tracks (by lower-case name; none
    /// while no way is found): such a trip is written with `[station]` rows (see [`placed`]).
    placed: BTreeMap<String, Vec<placed::Placed>>,
    /// The trips read with their stops on a track, as their files had them (by lower-case
    /// name; see [`kept`]).
    kept: BTreeMap<String, kept::Kept>,
    /// The trips' waypoints (by lower-case name), and what each had before its first one: taken
    /// out again, the trip has that back. Kept beside the timetable's files (see [`via`]).
    via: BTreeMap<String, Vec<via::Via>>,
    base: BTreeMap<String, std::sync::Arc<via::Base>>,
}

/// The line a track picked by hand carries in its header (text outside a `[keyword]` block,
/// which OMSI 2 and openOMSI pass over).
pub const BY_HAND: &str = "Paths picked by hand in openMapper";

fn key(name: &str) -> String {
    name.to_lowercase()
}

impl Timetable {
    /// Read `TTData` of the map folder `dir`; `order` is global.cfg's tile list.
    pub fn load(dir: &Path, order: &[TileKey]) -> Timetable {
        let d = TimetableData::load(dir);
        for e in &d.errors {
            log::warn!("timetable: {e}");
        }
        let n = (d.lines.len(), d.trips.len(), d.tracks.len(), d.bus_stops.len());
        if n != (0, 0, 0, 0) {
            log::info!("timetable: {} lines, {} trips, {} tracks, {} stops", n.0, n.1, n.2, n.3);
        }
        let mut calendar = omsi_map::Calendar::load(&omsi_cfg::resolve_path(dir, "Holidays.txt")).unwrap_or_default();
        // (in the order of the days, as the Lines window lists them)
        calendar.holidays.sort_by_key(|h| h.date);
        calendar.ranges.sort_by_key(|r| r.start);
        let hand = d.tracks.iter().filter(|t| marked_by_hand(&t.path)).map(|t| key(&track_name(t))).collect();
        let mut tt = Timetable { stops: d.bus_stops, links: d.stn_links, tracks: d.tracks, lines: d.lines, order: order.to_vec(), calendar, car_use: caruse::load_dir(dir), hand, ..Default::default() };
        for t in d.trips {
            tt.put_read_trip(t);
        }
        tt.keep_tracks();
        tt.load_vias(dir);
        tt
    }

    /// The trip's paths were picked by hand.
    pub fn by_hand(&self, trip: &str) -> bool {
        self.hand.contains(&key(self.track_of(trip)))
    }

    /// The trip's way as picked by hand (`track`, the station links between its stops along
    /// it, and where they lie on it), or (None) found along the roads again from now on.
    pub fn set_by_hand(&mut self, trip: &str, way: Option<(Vec<TrackEntry>, Vec<StnLink>, Vec<placed::Placed>)>) {
        // (the way is this from now on, whatever waypoints led it before)
        self.forget_vias(trip);
        match way {
            Some((track, links, placed)) => {
                let own = self.track_of(trip).to_string();
                self.hand.insert(key(&own));
                self.set_route(trip, track, links, placed);
                self.touch_track(&own);
            }
            None => {
                let own = self.track_of(trip).to_string();
                if self.hand.remove(&key(&own)) && self.track(trip).is_some() {
                    self.touch_track(&own);
                }
                if let Some(k) = self.kept.get_mut(&key(trip)) {
                    k.free = true;
                }
                self.touch_route(trip);
            }
        }
    }

    pub fn trip(&self, name: &str) -> Option<&Trip> {
        self.trips.iter().find(|t| t.name.eq_ignore_ascii_case(name))
    }

    pub fn trip_mut(&mut self, name: &str) -> Option<&mut Trip> {
        self.trips.iter_mut().find(|t| t.name.eq_ignore_ascii_case(name))
    }

    pub fn track(&self, name: &str) -> Option<&Track> {
        let name = self.track_of(name);
        self.tracks.iter().find(|t| track_name(t).eq_ignore_ascii_case(name))
    }

    /// The name stop object `id` has in the timetable.
    pub fn stop_name(&self, id: i64) -> Option<&str> {
        self.stops.iter().find(|s| s.object_id == id).map(|s| s.name.trim())
    }

    pub fn touch_line(&mut self, name: &str) {
        self.changed.insert(key(&format!("{name}.ttl")));
        self.removed.remove(&key(&format!("{name}.ttl")));
        self.mark();
    }

    /// The trip is saved with its stops on a track of its own (OMSI's type 1), not going by the
    /// station links (type 2).
    pub fn on_track(&self, name: &str) -> bool {
        self.placed.contains_key(&key(name))
    }

    /// The trip saved as type 1 (`own`) or type 2 from now on. The way it goes stays.
    pub fn set_on_track(&mut self, name: &str, own: bool) {
        let k = key(name);
        if own == self.on_track(name) || self.trip(name).is_none() {
            return;
        }
        if !self.vias(name).is_empty() {
            // (the way the waypoints led is kept as one picked by hand)
            let track = self.track_of(name).to_string();
            self.hand.insert(key(&track));
            self.touch_track(&track);
        }
        self.forget_vias(name);
        if own {
            self.placed.insert(k, Vec::new());
        } else {
            // (what it was read with goes: a way laid out there is kept as one picked by hand)
            let track = self.track_of(name).to_string();
            let authored = self.authored(name);
            if let Some(entries) = self.track(name).map(|t| t.entries.clone()) {
                if !track.eq_ignore_ascii_case(name) && !self.tracks.iter().any(|t| track_name(t).eq_ignore_ascii_case(name)) {
                    self.tracks.push(Track { path: format!("{name}.ttr").into(), entries });
                }
                if authored || self.by_hand(name) {
                    self.hand.insert(k.clone());
                    self.touch_track(name);
                }
            }
            self.kept.remove(&k);
            self.placed.remove(&k);
        }
        self.touch_route(name);
    }

    /// The trips to be saved as type 1 whose stops do not all lie on a way yet: written with
    /// their stops alone, the game has no route for them.
    pub fn without_way(&self) -> Vec<String> {
        self.trips.iter().filter(|t| t.stations.len() >= 2 && self.changed.contains(&key(&format!("{}.ttp", t.name))) && self.on_track(&t.name)).filter(|t| !self.kept.get(&key(&t.name)).is_some_and(|k| k.as_read(&t.stations)) && placed::rows(self, t).is_none()).map(|t| t.name.clone()).collect()
    }

    pub fn touch_trip(&mut self, name: &str) {
        self.changed.insert(key(&format!("{name}.ttp")));
        self.removed.remove(&key(&format!("{name}.ttp")));
        self.mark();
    }

    pub(super) fn touch_track(&mut self, name: &str) {
        self.changed.insert(key(&format!("{name}.ttr")));
        self.removed.remove(&key(&format!("{name}.ttr")));
    }

    pub fn touch_stops(&mut self) {
        self.stops_changed = true;
        self.touch_placed();
        self.mark();
    }

    /// A trip's stops changed: its route is found again.
    pub fn touch_route(&mut self, name: &str) {
        self.touch_trip(name);
        // (where its stops lay is no longer sure)
        if let Some(p) = self.placed.get_mut(&key(name)) {
            p.clear();
        }
        if let Some(k) = self.kept.get_mut(&key(name)) {
            k.moved = true;
        }
        self.reroute.insert(key(name));
    }

    /// Put back as it was (undo, redo) in place of `replaced`: every file of it is written
    /// again on the next save, and those only `replaced` had are taken away.
    pub fn restored(&mut self, replaced: &Timetable) {
        let names = |t: &Timetable| -> BTreeSet<String> {
            t.lines.iter().map(|l| key(&format!("{}.ttl", l.name))).chain(t.trips.iter().map(|x| key(&format!("{}.ttp", x.name)))).chain(t.tracks.iter().map(|x| key(&format!("{}.ttr", track_name(x))))).collect()
        };
        let mine = names(self);
        self.removed = names(replaced).difference(&mine).cloned().chain(replaced.removed.iter().cloned()).filter(|n| !mine.contains(n)).collect();
        self.changed = mine;
        self.stops_changed = true;
        self.links_changed = true;
        self.calendar_changed = true;
        let have: BTreeSet<String> = self.car_use.iter().map(|c| c.file.to_lowercase()).collect();
        self.car_removed = replaced.car_use.iter().map(|c| c.file.to_lowercase()).filter(|f| !have.contains(f)).chain(replaced.car_removed.iter().cloned()).filter(|f| !have.contains(f)).collect();
        self.car_changed = have;
        self.reroute.clear();
        self.none_clean();
        self.mark();
    }

    pub fn touch_calendar(&mut self) {
        self.calendar_changed = true;
        self.mark();
    }

    /// The same lines, trips, tours and stops (what the Lines window edits; not the routes
    /// found for them or what is still to be saved).
    pub fn same_content(&self, o: &Timetable) -> bool {
        let hand_tracks = |t: &Timetable| -> Vec<Track> { t.tracks.iter().filter(|x| t.hand.contains(&key(&track_name(x)))).cloned().collect() };
        self.lines == o.lines && self.trips == o.trips && self.stops == o.stops && self.calendar == o.calendar && self.car_use == o.car_use && self.hand == o.hand && self.via == o.via && self.kept.iter().map(|(n, k)| (n, k.strict, k.free, &k.track)).eq(o.kept.iter().map(|(n, k)| (n, k.strict, k.free, &k.track))) && hand_tracks(self) == hand_tracks(o)
    }

    /// A new line (its name made unique).
    pub fn add_line(&mut self, name: &str) -> String {
        let name = self.unique(name, |t, n| t.lines.iter().any(|l| l.name.eq_ignore_ascii_case(n)));
        self.lines.push(Line { name: name.clone(), user_allowed: true, priority: 1, ..Default::default() });
        self.touch_line(&name);
        name
    }

    pub fn rename_line(&mut self, old: &str, new: &str) -> Option<String> {
        let new = new.trim();
        if new.is_empty() || !valid_file_name(new) {
            return None;
        }
        if !old.eq_ignore_ascii_case(new) && self.lines.iter().any(|l| l.name.eq_ignore_ascii_case(new)) {
            return None;
        }
        let l = self.lines.iter_mut().find(|l| l.name == old)?;
        l.name = new.to_string();
        self.removed.insert(key(&format!("{old}.ttl")));
        self.changed.remove(&key(&format!("{old}.ttl")));
        self.touch_line(new);
        self.car_use_follow(old, Some(new));
        // the trips that show it as their line number
        let trips: Vec<String> = self.trips.iter().filter(|t| t.line.trim() == old).map(|t| t.name.clone()).collect();
        for t in trips {
            if let Some(t) = self.trip_mut(&t) {
                t.line = new.to_string();
            }
            self.touch_trip(&t);
        }
        Some(new.to_string())
    }

    /// A copy of a line under a new name (a variant to change): its trips copied with its
    /// name in theirs ("76_A-B" → "76 copy_A-B"), their ways along, its tours driving the
    /// copies. The copy's name.
    pub fn duplicate_line(&mut self, name: &str) -> Option<String> {
        let src = self.lines.iter().find(|l| l.name == name)?.clone();
        let new = self.add_line(&format!("{name} {}", crate::i18n::tr("copy", "копия")));
        let mut trips: BTreeSet<String> = src.tours.iter().flat_map(|t| t.trips.iter().map(|x| x.trip.clone())).collect();
        trips.extend(self.trips.iter().filter(|t| t.line.trim() == name).map(|t| t.name.clone()));
        let mut renamed: std::collections::HashMap<String, String> = Default::default();
        for t in trips {
            let Some(old) = self.trip(&t).cloned() else { continue };
            let base = match t.strip_prefix(&format!("{name}_")) {
                Some(rest) => format!("{new}_{rest}"),
                None => format!("{new}_{t}"),
            };
            let copy = self.unique(&base, |tt, n| tt.trips.iter().any(|x| x.name.eq_ignore_ascii_case(n)) || tt.tracks.iter().any(|x| track_name(x).eq_ignore_ascii_case(n)));
            let line = if old.line.trim() == name { new.clone() } else { old.line.clone() };
            self.trips.push(Trip { name: copy.clone(), line, path: Default::default(), ..old });
            self.touch_trip(&copy);
            if let Some(p) = self.placed.get(&key(&t)).cloned() {
                self.placed.insert(key(&copy), p);
            }
            if let Some(k) = self.kept.get(&key(&t)).cloned() {
                self.kept.insert(key(&copy), kept::Kept { track: None, ..k });
            }
            if let Some(track) = self.track(&t).map(|x| x.entries.clone()) {
                self.tracks.push(Track { path: format!("{copy}.ttr").into(), entries: track });
                self.changed.insert(key(&format!("{copy}.ttr")));
                if self.by_hand(&t) {
                    self.hand.insert(key(&copy));
                }
                self.copy_vias(&t, &copy);
            } else {
                self.reroute.insert(key(&copy));
            }
            renamed.insert(t.to_lowercase(), copy);
        }
        let l = self.lines.iter_mut().find(|l| l.name == new)?;
        l.user_allowed = src.user_allowed;
        l.priority = src.priority;
        l.tours = src.tours;
        for x in l.tours.iter_mut().flat_map(|t| t.trips.iter_mut()) {
            if let Some(n) = renamed.get(&x.trip.to_lowercase()) {
                x.trip = n.clone();
            }
        }
        self.touch_line(&new);
        Some(new)
    }

    /// Take a line away, and the trips no other line runs.
    pub fn delete_line(&mut self, name: &str) {
        let Some(i) = self.lines.iter().position(|l| l.name == name) else { return };
        let l = self.lines.remove(i);
        self.car_use_follow(name, None);
        self.removed.insert(key(&format!("{name}.ttl")));
        self.changed.remove(&key(&format!("{name}.ttl")));
        let mut trips: BTreeSet<String> = l.tours.iter().flat_map(|t| t.trips.iter().map(|x| x.trip.clone())).collect();
        trips.extend(self.trips.iter().filter(|t| t.line.trim() == name).map(|t| t.name.clone()));
        for t in trips {
            if !self.lines.iter().any(|l| l.tours.iter().any(|to| to.trips.iter().any(|x| x.trip.eq_ignore_ascii_case(&t)))) {
                self.delete_trip(&t);
            }
        }
        self.mark();
    }

    /// A new trip of a line, its stops `stops`: once its way is found, written with them on
    /// its track (OMSI's type 1).
    pub fn add_trip(&mut self, line: &str, name: &str, stops: Vec<i64>) -> String {
        // (nor one of a track other trips drive: it would be this one's too)
        let name = self.unique(name, |t, n| t.trips.iter().any(|x| x.name.eq_ignore_ascii_case(n)) || t.kept.values().any(|k| k.track.as_ref().is_some_and(|x| x.eq_ignore_ascii_case(n))));
        let terminus = stops.last().and_then(|id| self.stop_name(*id)).unwrap_or_default().to_string();
        self.trips.push(Trip {
            name: name.clone(),
            terminus,
            line: line.to_string(),
            stations: stops,
            profiles: vec![omsi_timetable::TripProfile { name: "standard".into(), factor: 10.0, ..Default::default() }],
            ..Default::default()
        });
        self.placed.insert(key(&name), Vec::new());
        self.touch_route(&name);
        name
    }

    pub fn rename_trip(&mut self, old: &str, new: &str) -> Option<String> {
        let new = new.trim();
        if new.is_empty() || !valid_file_name(new) {
            return None;
        }
        if !old.eq_ignore_ascii_case(new) && self.trip(new).is_some() {
            return None;
        }
        self.trip(old)?;
        let (own, same) = (self.track_of(old).eq_ignore_ascii_case(old), old.eq_ignore_ascii_case(new));
        // (a track other trips drive too keeps its name)
        let shared = own && !same && !self.sharers(old).is_empty();
        let own = own && !shared;
        if own && !same && self.tracks.iter().any(|t| track_name(t).eq_ignore_ascii_case(new)) && self.track(old).is_some() {
            return None;
        }
        if shared {
            self.kept.entry(key(old)).or_insert_with(|| kept::Kept { marked: true, ..Default::default() }).track = Some(old.to_string());
            self.base_drives(old, Some(old.to_string()));
        }
        self.trip_mut(old)?.name = new.to_string();
        // (a track of another name it drives stays that)
        for ext in if own { &["ttp", "ttr"][..] } else { &["ttp"] } {
            self.removed.insert(key(&format!("{old}.{ext}")));
            self.changed.remove(&key(&format!("{old}.{ext}")));
        }
        if let Some(t) = self.tracks.iter_mut().find(|t| own && track_name(t).eq_ignore_ascii_case(old)) {
            t.path = format!("{new}.ttr").into();
            self.changed.insert(key(&format!("{new}.ttr")));
        }
        if own && self.hand.remove(&key(old)) {
            self.hand.insert(key(new));
        }
        if let Some(p) = self.placed.remove(&key(old)) {
            self.placed.insert(key(new), p);
        }
        if let Some(k) = self.kept.remove(&key(old)) {
            self.kept.insert(key(new), k);
        }
        if let Some(v) = self.via.remove(&key(old)) {
            self.via.insert(key(new), v);
        }
        if let Some(b) = self.base.remove(&key(old)) {
            self.base.insert(key(new), b);
        }
        self.none_clean();
        for l in &mut self.lines {
            let mut hit = false;
            for t in l.tours.iter_mut().flat_map(|t| t.trips.iter_mut()) {
                if t.trip.eq_ignore_ascii_case(old) {
                    t.trip = new.to_string();
                    hit = true;
                }
            }
            if hit {
                self.changed.insert(key(&format!("{}.ttl", l.name)));
            }
        }
        self.touch_trip(new);
        Some(new.to_string())
    }

    /// Take a trip away, its track and the departures of it.
    pub fn delete_trip(&mut self, name: &str) {
        // (a track other trips drive too stays)
        let own = self.track_of(name).eq_ignore_ascii_case(name) && self.sharers(name).is_empty();
        if own {
            self.hand.remove(&key(name));
            self.tracks.retain(|t| !track_name(t).eq_ignore_ascii_case(name));
        }
        self.trips.retain(|t| !t.name.eq_ignore_ascii_case(name));
        for ext in if own { &["ttp", "ttr"][..] } else { &["ttp"] } {
            self.removed.insert(key(&format!("{name}.{ext}")));
            self.changed.remove(&key(&format!("{name}.{ext}")));
        }
        let mut touched = Vec::new();
        for l in &mut self.lines {
            let before: usize = l.tours.iter().map(|t| t.trips.len()).sum();
            for t in &mut l.tours {
                t.trips.retain(|x| !x.trip.eq_ignore_ascii_case(name));
            }
            if l.tours.iter().map(|t| t.trips.len()).sum::<usize>() != before {
                touched.push(l.name.clone());
            }
        }
        for l in touched {
            self.touch_line(&l);
        }
        self.reroute.remove(&key(name));
        self.placed.remove(&key(name));
        self.kept.remove(&key(name));
        self.forget_vias(name);
        self.mark();
    }

    /// The route found for a trip: its track (`<trip>.ttr`), the station links between its
    /// stops (`StnLinks.cfg`, which OMSI 2 drives a trip of `[station_typ2]` stops by) and
    /// where the stops lie on the track (for a trip made here, which drives the track).
    pub fn set_route(&mut self, trip: &str, track: Vec<TrackEntry>, links: Vec<StnLink>, placed: Vec<placed::Placed>) {
        let k = key(trip);
        if self.base.contains_key(&k) && self.put_back(trip) {
            return;
        }
        // (one read from its file keeps the links as they are: it drives its track, and they
        // may be other trips' way)
        let authored = self.authored(trip);
        if let Some(b) = self.kept.get(&k).filter(|b| !b.marked && !self.by_hand(trip)) {
            // the way it had: its files as they were
            let path = |e: &TrackEntry| e.values.iter().take(3).map(|v| *v as i64).collect::<Vec<_>>();
            if self.trip(trip).is_some_and(|t| t.stations == b.read.ids) && track.iter().map(path).eq(b.read.entries.iter().map(path)) {
                let read = b.read.clone();
                if let Some(b) = self.kept.get_mut(&k) {
                    b.moved = false;
                }
                self.placed.insert(k.clone(), read.placed.clone());
                let name = self.track_of(trip).to_string();
                if let Some(t) = self.tracks.iter_mut().find(|t| track_name(t).eq_ignore_ascii_case(&name)) {
                    if t.entries != read.entries {
                        t.entries = read.entries.clone();
                        self.touch_track(&name);
                    }
                    self.touch_trip(trip);
                    return;
                }
            }
        }
        // (the track it drives: the others that do are to follow, see [`Timetable::follow`])
        let own = self.track_of(trip).to_string();
        if let Some(b) = self.kept.get_mut(&k) {
            b.moved = true;
        }
        if let Some(p) = self.placed.get_mut(&key(trip)) {
            *p = placed;
            self.changed.insert(key(&format!("{trip}.ttp")));
            self.removed.remove(&key(&format!("{trip}.ttp")));
        }
        match self.tracks.iter_mut().find(|t| track_name(t).eq_ignore_ascii_case(&own)) {
            // (a track read from its file that goes the same way stays as the file has it)
            Some(t) if authored && same_way(&t.entries, &track) => {
                self.mark();
                return;
            }
            Some(t) => t.entries = track,
            None => self.tracks.push(Track { path: format!("{own}.ttr").into(), entries: track }),
        }
        self.changed.insert(key(&format!("{own}.ttr")));
        self.removed.remove(&key(&format!("{own}.ttr")));
        // (a trip made here drives its track as well: a link a trip of station links goes by is
        // left to that one)
        let typ1 = self.placed.contains_key(&k);
        for l in links.into_iter().filter(|_| !authored) {
            let theirs = typ1 && self.trips.iter().any(|t| !self.placed.contains_key(&key(&t.name)) && t.stations.windows(2).any(|w| w == [l.from_id, l.to_id]));
            if theirs && self.links.iter().any(|x| x.from_id == l.from_id && x.to_id == l.to_id) {
                continue;
            }
            self.lay_link(l);
        }
        self.mark();
    }

    /// A station link in place of the one between its stops, or at the end of the list.
    fn lay_link(&mut self, l: StnLink) {
        let at = self.links.iter().position(|x| x.from_id == l.from_id && x.to_id == l.to_id);
        self.links.retain(|x| !(x.from_id == l.from_id && x.to_id == l.to_id));
        let at = at.unwrap_or(self.links.len()).min(self.links.len());
        self.links.insert(at, l);
        self.links_changed = true;
    }

    /// The stop list brought in line with the map's stop objects (`stop_entries`): names and
    /// tiles follow the objects, new stops are added. True when anything changed.
    pub fn sync_stops(&mut self, entries: Vec<BusStopEntry>) -> bool {
        let mut changed = false;
        let mut followed = Vec::new();
        for e in entries {
            match self.stops.iter_mut().find(|s| s.object_id == e.object_id) {
                Some(s) => {
                    if s.name.trim() != e.name || s.group != e.group || s.params[0] != e.params[0] {
                        followed.push((s.clone(), e.clone()));
                        s.name = e.name;
                        s.group = e.group;
                        s.params[0] = e.params[0];
                        changed = true;
                    }
                }
                None => {
                    self.stops.push(e);
                    changed = true;
                }
            }
        }
        for (old, new) in followed {
            self.rows_follow(&old, &new);
        }
        if changed {
            self.touch_stops();
        }
        changed
    }

    /// `base`, or `base 2`, `base 3`… when `taken` says that is used.
    fn unique(&self, base: &str, taken: impl Fn(&Timetable, &str) -> bool) -> String {
        let base = base.trim();
        let base = if base.is_empty() { "1" } else { base };
        if !taken(self, base) {
            return base.to_string();
        }
        (2..).map(|i| format!("{base} {i}")).find(|n| !taken(self, n)).unwrap()
    }

    /// The tile indices made to count in `order` (tiles were added or taken away since
    /// the files were read): every file that holds one is written again.
    pub(crate) fn renumber_tiles(&mut self, order: &[TileKey]) {
        if self.order.is_empty() || self.order == order {
            self.order = order.to_vec();
            return;
        }
        let map = |i: f64| renumbered(&self.order, i, order);
        for s in &mut self.stops {
            s.group = map(s.group as f64) as i32;
        }
        let old = std::mem::take(&mut self.order);
        self.renumber_kept(|i| renumbered(&old, i, order));
        self.renumber_vias(|i| renumbered(&old, i, order));
        self.order = old;
        let map = |i: f64| renumbered(&self.order, i, order);
        for l in &mut self.links {
            for e in &mut l.entries {
                e.values[2] = map(e.values[2]);
            }
        }
        let names: Vec<String> = self.tracks.iter().map(track_name).collect();
        for t in &mut self.tracks {
            for e in &mut t.entries {
                if e.values.len() > 2 {
                    e.values[2] = map(e.values[2]);
                }
            }
        }
        for n in names {
            self.changed.insert(key(&format!("{n}.ttr")));
        }
        self.stops_changed = true;
        self.links_changed = true;
        self.touch_placed();
        self.order = order.to_vec();
    }
}

/// Tile index `i` of files written with the tile list `old`, counted in `order`.
fn renumbered(old: &[TileKey], i: f64, order: &[TileKey]) -> f64 {
    old.get(i as usize).and_then(|k| order.iter().position(|o| o == k)).map(|n| n as f64).unwrap_or(i)
}

/// The stops' tiles as their objects stand now (one moved over into another tile names
/// its new one), written on the next save.
pub fn follow_stop_tiles(doc: &mut Document) {
    if doc.timetable.stops.is_empty() {
        return;
    }
    let mut at: std::collections::HashMap<i64, i32> = std::collections::HashMap::new();
    for (i, k) in doc.order.iter().enumerate() {
        if let Some(t) = doc.tiles.get(k) {
            at.extend(t.tile.objects.iter().map(|o| (o.id, i as i32)));
            at.extend(t.tile.spline_attachments.iter().map(|a| (a.id, i as i32)));
        }
    }
    let tt = &mut doc.timetable;
    let moved = tt.stops.iter().any(|s| at.get(&s.object_id).is_some_and(|g| *g as f64 != renumbered(&tt.order, s.group as f64, &doc.order)));
    if !moved {
        return;
    }
    // (the indices counted in today's list first, then the moved ones set)
    tt.renumber_tiles(&doc.order);
    let mut followed = Vec::new();
    for s in &mut tt.stops {
        if let Some(g) = at.get(&s.object_id) {
            if s.group != *g {
                let old = s.clone();
                s.group = *g;
                followed.push((old, s.clone()));
            }
        }
    }
    for (old, new) in followed {
        tt.rows_follow(&old, &new);
    }
    tt.touch_stops();
}

/// The `Busstops.cfg` entries of stop objects (tile, IDCode): the name is the object's
/// first label, the number after the id its fourth (as OMSI's editor writes them). A stop
/// standing on a spline is an attachment of it, with labels of the same kind.
pub fn stop_entries(doc: &Document, ids: &[(TileKey, i64)]) -> Vec<BusStopEntry> {
    ids.iter()
        .filter_map(|&(k, id)| {
            let labels = doc.object(k, id).map(|o| &o.extra).or_else(|| doc.attachment(k, id).map(|a| &a.strings))?;
            let tile = doc.order.iter().position(|t| *t == k)?;
            let name = labels.first().map(|s| s.trim().to_string()).unwrap_or_default();
            let offset = labels.get(3).and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(0.0);
            Some(BusStopEntry { name, group: tile as i32, object_id: id, params: [offset, 0.0, 0.0] })
        })
        .collect()
}

/// Where stop object `id` stands (world), on the ground or on a spline.
pub fn stop_world(doc: &Document, files: &mut network::Files, id: i64) -> Option<glam::DVec3> {
    let Some((k, o)) = doc.tiles.iter().find_map(|(k, t)| t.tile.objects.iter().find(|o| o.id == id).map(|o| (*k, o))) else {
        let (k, _) = doc.tiles.iter().find(|(_, t)| t.tile.spline_attachments.iter().any(|a| a.id == id))?;
        return crate::selection::attachment_first(doc, *k, id).map(|r| r.pose.pos);
    };
    let abs = files.get(&o.file).map(|f| f.abs_height).unwrap_or(false);
    Some(doc.object_world(k, o, abs))
}

/// A name a file can have on every system.
pub fn valid_file_name(n: &str) -> bool {
    !n.chars().any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()) && n.trim() == n && !n.ends_with('.')
}

/// Both tracks take the same paths.
fn same_way(a: &[TrackEntry], b: &[TrackEntry]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.values.iter().take(3).eq(b.values.iter().take(3)))
}

pub fn track_name(t: &Track) -> String {
    t.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// What saving the timetable writes and takes away in the map folder `map_dir` (`order`:
/// the tile list as saved): only what changed. The map's save carries it out with its own
/// files, all or nothing; `saved` then marks it done.
pub fn plan(tt: &mut Timetable, map_dir: &Path, order: &[TileKey]) -> Vec<Op> {
    let mut ops = Vec::new();
    // (a tile taken away renumbers the files' tile indices even when nothing of the
    // timetable was edited)
    let held = !(tt.stops.is_empty() && tt.links.is_empty() && tt.tracks.is_empty());
    if !tt.dirty && !(held && !tt.order.is_empty() && tt.order != order) {
        tt.order = order.to_vec();
        return ops;
    }
    tt.renumber_tiles(order);
    let dir = map_dir.join("TTData");
    for f in &tt.removed {
        if let Some(p) = find_file(&dir, f) {
            ops.push(Op::Remove(p));
        }
    }
    // (a file there in another case is written under its own name: on a disk that ignores
    // case, writing the new name and removing the old would remove both)
    let at = |name: &str| find_file(&dir, &name.to_lowercase()).unwrap_or_else(|| dir.join(name));
    for f in &tt.changed {
        let (stem, ext) = f.rsplit_once('.').unwrap_or((f.as_str(), ""));
        let text = match ext {
            "ttl" => tt.lines.iter().find(|l| key(&l.name) == stem).map(|l| (l.name.clone(), line_text(l))),
            "ttp" => tt.trips.iter().find(|t| key(&t.name) == stem).map(|t| (t.name.clone(), placed::trip_file(tt, t))),
            "ttr" => tt.tracks.iter().find(|t| key(&track_name(t)) == stem).map(|t| (track_name(t), track_text_of(t, tt.hand.contains(stem)))),
            _ => None,
        };
        if let Some((name, text)) = text {
            ops.push(Op::Write(at(&format!("{name}.{ext}")), encode(&text)));
        }
    }
    if tt.stops_changed || !dir.join("Busstops.cfg").is_file() {
        ops.push(Op::Write(at("Busstops.cfg"), encode(&busstops_text(&tt.stops))));
    }
    if tt.links_changed {
        ops.push(Op::Write(at("StnLinks.cfg"), encode(&stnlinks_text(&tt.links, &tt.stops))));
    }
    if tt.calendar_changed {
        let p = find_file(map_dir, "holidays.txt").unwrap_or_else(|| map_dir.join("Holidays.txt"));
        ops.push(Op::Write(p, encode(&holidays_text(&tt.calendar))));
    }
    ops.extend(via::plan(tt, &dir));
    ops.extend(caruse::plan(tt, map_dir));
    ops
}

impl Timetable {
    /// A station link set by hand: the one between `was` goes, `link` (if any) takes its
    /// place, or that of the one there is between its own stops.
    pub fn put_link(&mut self, was: Option<(i64, i64)>, link: Option<StnLink>) {
        let at = was.and_then(|(a, b)| self.links.iter().position(|l| l.from_id == a && l.to_id == b));
        if let Some(i) = at {
            self.links.remove(i);
        }
        if let Some(l) = link {
            self.links.retain(|x| !(x.from_id == l.from_id && x.to_id == l.to_id));
            let i = at.unwrap_or(self.links.len()).min(self.links.len());
            self.links.insert(i, l);
        }
        self.links_changed = true;
        self.mark();
    }

    /// (a number never given twice: undo puts an older timetable back, with its older count)
    pub(crate) fn mark(&mut self) {
        self.dirty = true;
        self.edit = crate::doc::next_rev();
    }

    /// Bring the tile indices in line with the map's tile list here, where `plan` would on the
    /// copy a background save writes from: this timetable must end up the same as the files.
    pub(crate) fn follow_order(&mut self, order: &[TileKey]) {
        self.none_clean();
        let held = !(self.stops.is_empty() && self.links.is_empty() && self.tracks.is_empty());
        if held && !self.order.is_empty() && self.order != order {
            self.renumber_tiles(order);
            self.mark();
        } else {
            self.order = order.to_vec();
        }
    }
}

/// The planned files were written.
pub fn saved(tt: &mut Timetable) {
    tt.removed.clear();
    tt.changed.clear();
    tt.stops_changed = false;
    tt.links_changed = false;
    tt.calendar_changed = false;
    tt.none_clean();
    caruse::saved(tt);
    tt.dirty = false;
}

/// Write what changed into `map_dir/TTData` by itself (all or nothing).
#[cfg(test)]
pub fn save_to(tt: &mut Timetable, map_dir: &Path, order: &[TileKey]) -> anyhow::Result<()> {
    let ops = plan(tt, map_dir, order);
    crate::doc::safe::commit(&ops)?;
    saved(tt);
    Ok(())
}

/// The track file says its paths were picked by hand ([`BY_HAND`]).
fn marked_by_hand(path: &Path) -> bool {
    header_says(path, "[track_entry]", BY_HAND)
}

/// The file has the line `what` in its header, before the first `entry`.
fn header_says(path: &Path, entry: &str, what: &str) -> bool {
    let Ok(b) = std::fs::read(path) else { return false };
    let text = if b.starts_with(&[0xFF, 0xFE]) {
        String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
    } else {
        String::from_utf8_lossy(&b).into_owned()
    };
    text.split(entry).next().unwrap_or_default().contains(what)
}

/// A file of the folder by its lower-case name.
fn find_file(dir: &Path, lower: &str) -> Option<std::path::PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase() == lower).unwrap_or(false))
}

/// The text as OMSI 2 writes TTData: Windows-1252 with CR LF; text that code page cannot
/// hold (Cyrillic stop names) as UTF-16 with a byte order mark, which openOMSI reads too.
pub fn encode(text: &str) -> Vec<u8> {
    let crlf = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let (bytes, _, lossy) = omsi_cfg::codepage::CodePage::Windows1252.encoding().encode(&crlf);
    if !lossy {
        return bytes.into_owned();
    }
    let mut out = vec![0xFF, 0xFE];
    for u in crlf.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

fn header(kind: &str) -> String {
    let rule = "-".repeat(kind.len() + 2);
    format!("{rule}\n{kind}\n{rule}\n\nCreated with openMapper {}\n\n", env!("CARGO_PKG_VERSION"))
}

/// A number as OMSI writes the fractional ones in TTData (ten decimals).
fn f10(v: f64) -> String {
    format!("{v:.10}")
}

/// An id or index kept whole.
fn int(v: f64) -> String {
    format!("{}", v.round() as i64)
}

pub fn busstops_text(stops: &[BusStopEntry]) -> String {
    let mut o = header("Time Table BusStopList File");
    for s in stops {
        o.push_str(&format!("[busstop]\n{}\n{}\n{}\n{}\n{}\n{}\n\n\n", s.name.trim(), s.group, s.object_id, f10(s.params[0]), int(s.params[1]), int(s.params[2])));
    }
    o
}

pub fn stnlinks_text(links: &[StnLink], stops: &[BusStopEntry]) -> String {
    let name = |id: i64| stops.iter().find(|s| s.object_id == id).map(|s| s.name.trim().to_string()).unwrap_or_else(|| id.to_string());
    let mut o = header("Time Table StnLinkList File");
    for l in links {
        o.push_str(&format!("{} ==> {}\n\n[StnLink]\n{}\n{}\n{}\n", name(l.from_id), name(l.to_id), f10(l.length), l.from_id, l.to_id));
        for (i, p) in l.params.iter().enumerate() {
            // (the last two: a flag and the index of the last entry)
            o.push_str(&if i < 4 { f10(*p) } else { int(*p) });
            o.push('\n');
        }
        o.push('\n');
        for (i, e) in l.entries.iter().enumerate() {
            o.push_str(&stnlink_entry_text(i, e));
        }
    }
    o
}

fn stnlink_entry_text(i: usize, e: &StnLinkEntry) -> String {
    let v = &e.values;
    format!("   {i}:\n[StnLink_entry]\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n\n", int(v[0]), int(v[1]), int(v[2]), f10(v[3]), int(v[4]), int(v[5]), int(v[6]))
}

pub fn trip_text(t: &Trip) -> String {
    trip_text_of(t, false)
}

/// The trip's text; its stops placed here ([`placed`]), it says so in its header.
fn trip_text_of(t: &Trip, placed: bool) -> String {
    let mut o = header("Time Table Trip File");
    if placed {
        o.push_str(placed::PLACED);
        o.push_str("\n\n");
    }
    o.push_str(&format!("[trip]\n{}\n{}\n{}\n\n", t.display_name, t.terminus, t.line));
    if t.train_reverse {
        o.push_str("[trainreverse]\n\n");
    }
    o.push_str(".........................\n        Stations\n.........................\n\n");
    for s in &t.stations {
        o.push_str(&format!("[station_typ2]\n{s}\n\n"));
    }
    for s in &t.stations_legacy {
        o.push_str("[station]\n");
        for l in s {
            o.push_str(l);
            o.push('\n');
        }
        o.push('\n');
    }
    o.push_str("\n.........................\n        Profiles\n.........................\n\n");
    for p in &t.profiles {
        o.push_str(&format!("[profile]\n{}\n{:.3}\n\n", p.name, p.factor));
        for (i, v) in &p.man_arr_time {
            o.push_str(&format!("[profile_man_arr_time]\n{i}\n{v:.3}\n"));
        }
        for (i, v) in &p.man_dep_time {
            o.push_str(&format!("[profile_man_dep_time]\n{i}\n{v:.3}\n"));
        }
        for (i, v) in &p.other_stopping {
            o.push_str(&format!("[profile_otherstopping]\n{i}\n{v}\n"));
        }
        o.push('\n');
    }
    o
}

pub fn track_text(t: &Track) -> String {
    track_text_of(t, false)
}

/// The track's text; picked by hand, it says so in its header.
pub fn track_text_of(t: &Track, by_hand: bool) -> String {
    let mut o = header("Time Table Track File");
    if by_hand {
        o.push_str(BY_HAND);
        o.push_str("\n\n");
    }
    for (i, e) in t.entries.iter().enumerate() {
        o.push_str(&format!("   {i}:\n[track_entry]\n"));
        for (k, v) in e.values.iter().enumerate() {
            // id, path, tile, internal number: whole; then the length and the rest
            o.push_str(&if k == 4 { f10(*v) } else if v.fract() == 0.0 { int(*v) } else { f10(*v) });
            o.push('\n');
        }
        o.push('\n');
    }
    o
}

/// `Holidays.txt` as OMSI 2 has it: per year its school holidays (`[holidays]` first day,
/// last day, name), then its public holidays (`[holiday]` day, name).
pub fn holidays_text(c: &omsi_map::Calendar) -> String {
    let mut years: BTreeSet<i32> = c.ranges.iter().map(|r| r.start / 10_000).chain(c.holidays.iter().map(|h| h.date / 10_000)).collect();
    if years.is_empty() {
        years.insert(0);
    }
    let mut o = String::new();
    for y in years {
        o.push_str(&format!("-----------------{y}------------------------------\n\n"));
        let mut ranges: Vec<_> = c.ranges.iter().filter(|r| r.start / 10_000 == y).collect();
        ranges.sort_by_key(|r| r.start);
        for r in ranges {
            o.push_str(&format!("[holidays]\n{}\n{}\n{}\n\n", r.start, r.end, r.name.trim()));
        }
        o.push_str("..............................\n\n");
        let mut days: Vec<_> = c.holidays.iter().filter(|h| h.date / 10_000 == y).collect();
        days.sort_by_key(|h| h.date);
        for h in days {
            o.push_str(&format!("[holiday]\n{}\n{}\n\n", h.date, h.name.trim()));
        }
    }
    o
}

pub fn line_text(l: &Line) -> String {
    let mut o = header("Time Table Line File");
    if l.user_allowed {
        o.push_str("[userallowed]\n\n");
    }
    o.push_str(&format!("[priority]\n{}\n", l.priority));
    for t in &l.tours {
        o.push_str("------------------------------------\n\n");
        o.push_str(&format!("[newtour]\n{}\n{}\n{}\n\n------------------------------------\n\n", t.number, t.ai_group, t.extra));
        for tr in &t.trips {
            let secs = (tr.departure as f64 * 60.0).round() as i64;
            o.push_str(&format!("  Dep.: {}:{}:{}\n", secs / 3600, secs / 60 % 60, secs % 60));
            o.push_str(&format!("[addtrip]\n{}\n{}\n{:.3}\n\n", tr.trip, tr.profile, tr.departure));
        }
    }
    o
}

/// When a trip is at each of its stops (minutes after it leaves): (arrival, departure, the
/// profile fixes it), as openOMSI reckons them: the first stop at 0, the last at the
/// profile's time, the fixed ones as given and the others spread between them by the
/// distance along the route (`legs`: metres from each stop to the next; a missing leg
/// counts 500 m, as there).
pub fn stop_times(n: usize, legs: &[f64], p: &omsi_timetable::TripProfile) -> Vec<(f32, f32, bool)> {
    let duration = if p.factor > 0.0 { p.factor } else { 10.0 };
    let mut arr: Vec<Option<f32>> = vec![None; n];
    let mut dep: Vec<Option<f32>> = vec![None; n];
    for &(i, m) in &p.man_arr_time {
        if let Some(a) = usize::try_from(i).ok().and_then(|i| arr.get_mut(i)) {
            *a = Some(m);
        }
    }
    for &(i, m) in &p.man_dep_time {
        if let Some(d) = usize::try_from(i).ok().and_then(|i| dep.get_mut(i)) {
            *d = Some(m);
        }
    }
    let fixed: Vec<bool> = (0..n).map(|i| arr[i].is_some() || dep[i].is_some()).collect();
    if n > 0 && !fixed[0] {
        dep[0] = Some(0.0);
    }
    if n > 1 && !fixed[n - 1] {
        arr[n - 1] = Some(duration);
    }
    let mut along = vec![0.0f64; n];
    for i in 1..n {
        along[i] = along[i - 1] + legs.get(i - 1).copied().filter(|l| *l > 0.0).unwrap_or(500.0).max(1.0);
    }
    let timed: Vec<usize> = (0..n).filter(|&i| arr[i].is_some() || dep[i].is_some()).collect();
    let mut out = Vec::with_capacity(n);
    let mut last = 0.0f32;
    for i in 0..n {
        let (a, d) = match (arr[i], dep[i]) {
            (Some(a), Some(d)) => (a, d.max(a)),
            (Some(a), None) => (a, a),
            (None, Some(d)) => (d, d),
            (None, None) => {
                let p = timed.iter().rev().find(|&&k| k < i).copied();
                let q = timed.iter().find(|&&k| k > i).copied();
                let t = match (p, q) {
                    (Some(p), Some(q)) => {
                        let t0 = dep[p].or(arr[p]).unwrap_or(0.0);
                        let t1 = arr[q].or(dep[q]).unwrap_or(t0);
                        let span = along[q] - along[p];
                        if span > 0.0 { t0 + (t1 - t0) * ((along[i] - along[p]) / span) as f32 } else { t0 }
                    }
                    (Some(p), None) => dep[p].or(arr[p]).unwrap_or(0.0),
                    (None, Some(q)) => arr[q].or(dep[q]).unwrap_or(0.0),
                    (None, None) => 0.0,
                };
                (t, t)
            }
        };
        let a = a.max(last);
        let d = d.max(a);
        last = d;
        out.push((a, d, fixed[i]));
    }
    out
}

/// Fix stop `i`'s time in a trip's profile (minutes after it leaves; the last stop its
/// arrival, the others their departure), or let it follow the distance again (None).
pub fn set_stop_time(p: &mut omsi_timetable::TripProfile, n: usize, i: usize, m: Option<f32>) {
    let k = i as i32;
    p.man_arr_time.retain(|x| x.0 != k);
    p.man_dep_time.retain(|x| x.0 != k);
    if let Some(m) = m {
        if i + 1 == n {
            p.man_arr_time.push((k, m));
            p.man_arr_time.sort_by_key(|x| x.0);
        } else {
            p.man_dep_time.push((k, m));
            p.man_dep_time.sort_by_key(|x| x.0);
        }
    }
}

/// Minutes after midnight as "h:mm" (past midnight: 24:10 …).
pub fn clock(minutes: f32) -> String {
    let m = minutes.round().max(0.0) as i64;
    format!("{}:{:02}", m / 60, m % 60)
}


#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod retime_tests;
#[cfg(test)]
mod steer_tests;
