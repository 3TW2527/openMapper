//! Waypoints of a trip: paths its way must take between two of its stops. Only the piece between
//! those two is found anew (see [`super::steer`]), from the way the trip had before its first
//! waypoint ([`Base`]): with the last one taken out it has that back, to the letter. What the
//! game reads is the track found; the waypoints themselves are kept beside it in [`FILE`].

use std::path::Path;
use std::sync::Arc;

use glam::DVec3;
use omsi_timetable::{BusStopEntry, StnLink, StnLinkEntry, TrackEntry, Trip};
use serde::{Deserialize, Serialize};

use super::kept::{Kept, Read};
use super::network::{Network, PathKey};
use super::placed::Placed;
use super::route::{self, Problem, Route, Ways};
use super::steer::{self, Why};
use super::{key, same_way, track_name, Timetable};
use crate::doc::safe::Op;
use crate::doc::TileKey;

/// The file in `TTData` the waypoints are kept in (neither OMSI 2 nor openOMSI reads it).
pub const FILE: &str = "openMapper waypoints.json";

/// What a [`Via`] without a path has in its place: the piece is straightened.
const STRAIGHT: PathKey = PathKey { tile: (0, 0), id: -1, path: usize::MAX };
/// A path the way takes after a stop, on to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Via {
    /// The stop before it: its place in the trip, and its IDCode (the place follows it when
    /// stops are put in or taken out).
    pub after: usize,
    pub stop: i64,
    pub path: PathKey,
}

impl Via {
    /// No path, but the shortest way from that stop to the next.
    pub fn straight(after: usize, stop: i64) -> Via {
        Via { after, stop, path: STRAIGHT }
    }

    pub fn is_straight(&self) -> bool {
        self.path == STRAIGHT
    }

    /// Where its stop is in `stations` now, the nearest to where it was; None: gone, or the
    /// last, with no way on.
    fn placed(mut self, stations: &[i64]) -> Option<Via> {
        self.after = (0..stations.len()).filter(|&i| stations[i] == self.stop).min_by_key(|&i| i.abs_diff(self.after))?;
        (self.after + 1 < stations.len()).then_some(self)
    }
}

impl Timetable {
    /// The trip's waypoints, in the order the way takes them.
    pub fn vias(&self, trip: &str) -> Vec<Via> {
        let (Some(t), Some(v)) = (self.trip(trip), self.via.get(&key(trip))) else { return Vec::new() };
        let mut out: Vec<Via> = v.iter().filter_map(|v| v.placed(&t.stations)).collect();
        out.sort_by_key(|v| v.after);
        out
    }

    /// The trip's waypoints set: its way is found again.
    pub fn set_vias(&mut self, trip: &str, vias: Vec<Via>) {
        if !vias.is_empty() {
            let b = self.base_of(trip);
            self.base.insert(key(trip), b);
        }
        if vias.is_empty() {
            self.via.remove(&key(trip));
        } else {
            self.via.insert(key(trip), vias);
        }
        self.touch_route(trip);
    }

    /// The stop at `i` is taken out of the trip (its stops still as they were): the
    /// waypoints after it go to the stop before.
    pub fn vias_without_stop(&mut self, trip: &str, i: usize) {
        let mut v = self.vias(trip);
        if v.is_empty() {
            return;
        }
        let before = i.checked_sub(1).and_then(|k| self.trip(trip)?.stations.get(k).copied());
        v.retain_mut(|x| {
            if x.after > i {
                x.after -= 1;
            } else if x.after == i {
                let Some(stop) = before else { return false };
                (x.after, x.stop) = (i - 1, stop);
            }
            true
        });
        self.set_vias(trip, v);
    }
}

/// What a trip had before its first waypoint.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Base {
    stations: Vec<i64>,
    /// Its track's paths (None: it had none), and whether they were picked by hand.
    entries: Option<Vec<TrackEntry>>,
    hand: bool,
    placed: Option<Vec<Placed>>,
    kept: Option<Kept>,
    /// The station links between its stops.
    links: Vec<((i64, i64), Option<StnLink>)>,
    /// The other trips of its track: their stops, and where those lay.
    others: Vec<Other>,
    /// The files that were as saved then, and are still: given back the same they need not be
    /// written. The trip as it was, to tell whether it was edited since.
    clean: Vec<String>,
    trip: Trip,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Other {
    trip: Trip,
    placed: Vec<Placed>,
    kept: Option<Kept>,
}

impl Timetable {
    /// What the trip had before its first waypoint: now, where it has none.
    pub fn base_of(&self, trip: &str) -> Arc<Base> {
        let k = key(trip);
        if let Some(b) = self.base.get(&k).filter(|_| self.via.contains_key(&k)) {
            return b.clone();
        }
        let t = self.trip(trip).cloned().unwrap_or_default();
        let links = t.stations.windows(2).map(|w| ((w[0], w[1]), self.links.iter().find(|l| (l.from_id, l.to_id) == (w[0], w[1])).cloned())).collect();
        let others: Vec<Other> = self.sharers(trip).iter().filter_map(|s| Some(Other { trip: self.trip(s)?.clone(), placed: self.placed.get(&key(s))?.clone(), kept: self.kept.get(&key(s)).cloned() })).collect();
        let mut clean = vec![format!("{k}.ttp"), format!("{}.ttr", key(self.track_of(trip)))];
        clean.extend(others.iter().map(|o| format!("{}.ttp", key(&o.trip.name))));
        clean.retain(|f| !self.changed.contains(f));
        Arc::new(Base {
            stations: t.stations.clone(),
            entries: self.track(trip).map(|t| t.entries.clone()),
            hand: self.by_hand(trip),
            placed: self.placed.get(&k).cloned(),
            kept: self.kept.get(&k).cloned(),
            links,
            others,
            clean,
            trip: t,
        })
    }

    /// The trip has what it had before its waypoints again (they are put back into that, where
    /// it still has some). True: that is all, its stops being the same.
    pub(crate) fn put_back(&mut self, trip: &str) -> bool {
        let k = key(trip);
        let Some(b) = self.base.get(&k).cloned() else { return false };
        match &b.kept {
            Some(x) => self.kept.insert(k.clone(), x.clone()),
            None => self.kept.remove(&k),
        };
        match &b.placed {
            Some(x) => self.placed.insert(k.clone(), x.clone()),
            None => self.placed.remove(&k),
        };
        let track = self.track_of(trip).to_string();
        self.set_track_by_hand(&track, b.hand);
        let at = self.tracks.iter().position(|t| track_name(t).eq_ignore_ascii_case(&track));
        match (&b.entries, at) {
            (Some(e), Some(i)) if self.tracks[i].entries != *e => self.tracks[i].entries = e.clone(),
            (Some(_), Some(_)) | (None, None) => {}
            (Some(e), None) => self.tracks.push(omsi_timetable::Track { path: format!("{track}.ttr").into(), entries: e.clone() }),
            (None, Some(i)) => {
                self.tracks.remove(i);
                self.changed.remove(&key(&format!("{track}.ttr")));
                self.removed.insert(key(&format!("{track}.ttr")));
            }
        }
        if b.entries.is_some() {
            self.touch_track(&track);
        }
        for ((from, to), link) in &b.links {
            let now = self.links.iter().position(|l| (l.from_id, l.to_id) == (*from, *to));
            match (now, link) {
                (Some(i), Some(l)) if self.links[i] == *l => {}
                (_, Some(l)) => self.lay_link(l.clone()),
                (Some(i), None) => {
                    self.links.remove(i);
                    self.links_changed = true;
                }
                (None, None) => {}
            }
        }
        self.touch_trip(trip);
        if !self.vias(trip).is_empty() {
            return false;
        }
        self.via.remove(&k);
        // (the others of its track take theirs up in `follow`)
        if b.others.is_empty() {
            self.base.remove(&k);
        }
        let same = self.trip(trip).is_some_and(|t| t.stations == b.stations);
        if same {
            if self.trip(trip) == Some(&b.trip) {
                self.still_clean(&b, &format!("{k}.ttp"));
            }
            self.still_clean(&b, &format!("{}.ttr", key(&track)));
        }
        same && b.entries.is_some()
    }

    /// Trip `name`, whose track is `now` again what it was before its waypoints: trip `other`,
    /// that drives it too, has its stops where they lay then. False: it is to be looked for.
    pub(super) fn sharer_back(&mut self, name: &str, other: &str, now: &[TrackEntry]) -> bool {
        if self.via.contains_key(&key(name)) {
            return false;
        }
        let Some(b) = self.base.get(&key(name)).cloned().filter(|b| b.entries.as_deref() == Some(now)) else { return false };
        let Some(o) = b.others.iter().find(|o| o.trip.name.eq_ignore_ascii_case(other)) else { return false };
        if self.trip(other).is_none_or(|t| t.stations != o.trip.stations) {
            return false;
        }
        self.forget_vias(other);
        self.placed.insert(key(other), o.placed.clone());
        match &o.kept {
            Some(x) => self.kept.insert(key(other), x.clone()),
            None => self.kept.remove(&key(other)),
        };
        self.touch_trip(other);
        if self.trip(other) == Some(&o.trip) {
            self.still_clean(&b, &format!("{}.ttp", key(other)));
        }
        true
    }

    fn still_clean(&mut self, b: &Base, file: &str) {
        if b.clean.iter().any(|f| f == file) {
            self.changed.remove(file);
        }
    }

    /// What is given back is to be written again: the files are not what they were.
    pub(super) fn none_clean(&mut self) {
        for b in self.base.values_mut().filter(|b| !b.clean.is_empty()) {
            Arc::make_mut(b).clean.clear();
        }
    }

    /// The trip has no waypoints any more, the way they led it stays.
    pub(super) fn forget_vias(&mut self, trip: &str) {
        self.via.remove(&key(trip));
        self.base.remove(&key(trip));
    }

    /// Trip `copy` has the waypoints of `trip`, whose way it drives on a track of its own.
    pub(super) fn copy_vias(&mut self, trip: &str, copy: &str) {
        let (Some(v), Some(b)) = (self.via.get(&key(trip)).cloned(), self.base.get(&key(trip))) else { return };
        let mut b = (**b).clone();
        b.others.clear();
        b.clean.clear();
        if let Some(k) = &mut b.kept {
            k.track = None;
        }
        self.via.insert(key(copy), v);
        self.base.insert(key(copy), Arc::new(b));
    }

    /// The trip drives track `track` (None: one of its own name) from now on, also once its
    /// waypoints are taken out.
    pub(super) fn base_drives(&mut self, trip: &str, track: Option<String>) {
        if let Some(b) = self.base.get_mut(&key(trip)) {
            let b = Arc::make_mut(b);
            let k = b.kept.get_or_insert_with(|| Kept { marked: true, ..Default::default() });
            (k.track, k.nameless) = (track, false);
            b.others.clear();
            b.clean.clear();
        }
    }

    /// The rows given back follow a stop renamed or moved to another tile.
    pub(super) fn vias_follow(&mut self, old: &BusStopEntry, new: &BusStopEntry) {
        for b in self.base.values_mut() {
            let b = Arc::make_mut(b);
            b.kept.iter_mut().chain(b.others.iter_mut().filter_map(|o| o.kept.as_mut())).for_each(|k| k.rename(old, new));
            b.clean.clear();
        }
    }

    /// The tile indices of what is given back, counted by `map`.
    pub(super) fn renumber_vias(&mut self, map: impl Fn(f64) -> f64) {
        for b in self.base.values_mut() {
            Arc::make_mut(b).renumber(&map);
        }
    }
}

/// The tile indices of track entries, counted by `map`.
pub(super) fn renumber(entries: &mut [TrackEntry], map: &impl Fn(f64) -> f64) {
    for i in entries.iter_mut().filter_map(|e| e.values.get_mut(2)) {
        *i = map(*i);
    }
}

impl Base {
    fn renumber(&mut self, map: &impl Fn(f64) -> f64) {
        if let Some(e) = &mut self.entries {
            renumber(e, map);
        }
        for k in self.kept.iter_mut().chain(self.others.iter_mut().filter_map(|o| o.kept.as_mut())) {
            k.renumber(map);
        }
        for e in self.links.iter_mut().filter_map(|l| l.1.as_mut()).flat_map(|l| l.entries.iter_mut()) {
            e.values[2] = map(e.values[2]);
        }
        self.clean.clear();
    }

    /// The way through `stations` as it was without waypoints.
    #[allow(clippy::too_many_arguments)]
    fn way(&self, net: &Network, order: &[TileKey], stations: &[i64], positions: &[Option<DVec3>], left_hand: bool, ways: Option<Ways>, shared: bool) -> Route {
        let lanes = self.entries.as_ref().and_then(|e| super::way::lanes_of_track(net, e, order).into_iter().collect::<Option<Vec<usize>>>()).filter(|l| !l.is_empty());
        if self.hand {
            if let Some(l) = &lanes {
                return super::way::along(net, l, positions, left_hand);
            }
        }
        let fits = |r: &Route| ways.is_none() || r.ways == ways;
        if let Some(k) = self.kept.as_ref().filter(|k| !self.hand && !k.free && !k.read.entries.is_empty() && positions.len() >= 2) {
            let track = super::way::lanes_of_track(net, &k.read.entries, order);
            if track.iter().any(|l| l.is_some()) {
                let r = super::kept::mend(net, &track, &k.read, stations, positions, left_hand, k.marked || k.strict, shared);
                if fits(&r) {
                    return r;
                }
            }
        }
        if let Some(l) = lanes.filter(|l| self.stations == stations && super::way::gaps(net, l).is_empty()) {
            let r = Route { by_hand: false, ..super::way::along(net, &l, positions, left_hand) };
            if r.ok() && fits(&r) {
                return r;
            }
        }
        route::find_via(net, positions, left_hand, ways, &[])
    }
}

/// The way of trip `name` where it has waypoints, or had until just now: from what it was before
/// them, each piece with one led over it. `ways`: what it is to drive on.
pub fn way(net: &Network, tt: &Timetable, name: &str, order: &[TileKey], positions: &[Option<DVec3>], left_hand: bool, ways: Option<Ways>) -> Option<Route> {
    let vias = tt.vias(name);
    if vias.is_empty() && !tt.base.contains_key(&key(name)) {
        return None;
    }
    Some(match way_over(net, tt, name, order, positions, left_hand, ways, &vias) {
        Ok(r) => r,
        Err((mut r, leg, _)) => {
            r.problems.push(Problem::NoWay(leg));
            r
        }
    })
}

/// The way of trip `name` were its waypoints `vias`. Err: the way without them, after which stop
/// it cannot be led so, and why.
#[allow(clippy::too_many_arguments)]
pub fn way_over(net: &Network, tt: &Timetable, name: &str, order: &[TileKey], positions: &[Option<DVec3>], left_hand: bool, ways: Option<Ways>, vias: &[Via]) -> Result<Route, (Route, usize, Why)> {
    let stations = tt.trip(name).map(|t| t.stations.clone()).unwrap_or_default();
    // (one that had waypoints until now goes back to what it was)
    let base = tt.base.get(&key(name)).cloned().unwrap_or_else(|| tt.base_of(name));
    let r = base.way(net, order, &stations, positions, left_hand, ways, !tt.sharers(name).is_empty());
    steer::led(net, &r, &lanes(net, vias)).map_err(|(leg, why)| (r, leg, why))
}

/// The waypoints as lanes to route over: after which stop, and the ways along the path (none: a
/// piece straightened; a path gone from the map is passed over).
pub fn lanes(net: &Network, vias: &[Via]) -> Vec<(usize, Vec<usize>)> {
    vias.iter().filter_map(|v| if v.is_straight() { Some((v.after, Vec::new())) } else { net.by_key.get(&v.path).filter(|l| !l.is_empty()).map(|l| (v.after, l.clone())) }).collect()
}

// --- the file ---

#[derive(Serialize, Deserialize)]
struct File {
    /// The map's tiles in the order the tile numbers count them.
    order: Vec<TileKey>,
    trips: Vec<Saved>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    trip: String,
    /// After which stop, its IDCode, the path's tile, IDCode and number (None: straightened).
    vias: Vec<(usize, i64, Option<(TileKey, i64, usize)>)>,
    /// The track they led: changed since, they say nothing any more.
    track: Vec<Vec<f64>>,
    stations: Vec<i64>,
    entries: Option<Vec<Vec<f64>>>,
    hand: bool,
    placed: Option<Vec<(usize, f64, f64)>>,
    kept: Option<SavedKept>,
    links: Vec<SavedLink>,
    others: Vec<SavedOther>,
}

#[derive(Serialize, Deserialize)]
struct SavedKept {
    rows: Vec<Vec<String>>,
    ids: Vec<i64>,
    placed: Vec<(usize, f64, f64)>,
    entries: Vec<Vec<f64>>,
    track: Option<String>,
    /// Nameless, marked, moved, strict, free.
    flags: [bool; 5],
}

/// From, to, and the link: its length, its numbers and its paths.
type SavedLink = (i64, i64, Option<(f64, [f64; 6], Vec<[f64; 7]>)>);

#[derive(Serialize, Deserialize)]
struct SavedOther {
    trip: String,
    stations: Vec<i64>,
    placed: Vec<(usize, f64, f64)>,
    kept: Option<SavedKept>,
}

fn values(e: &[TrackEntry]) -> Vec<Vec<f64>> {
    e.iter().map(|e| e.values.clone()).collect()
}

fn entries(v: Vec<Vec<f64>>) -> Vec<TrackEntry> {
    v.into_iter().map(|values| TrackEntry { values }).collect()
}

fn places(p: &[Placed]) -> Vec<(usize, f64, f64)> {
    p.iter().map(|p| (p.entry, p.off, p.along)).collect()
}

fn placed(v: Vec<(usize, f64, f64)>) -> Vec<Placed> {
    v.into_iter().map(|(entry, off, along)| Placed { entry, off, along }).collect()
}

impl SavedKept {
    fn of(k: &Kept) -> SavedKept {
        SavedKept { rows: k.read.rows.clone(), ids: k.read.ids.clone(), placed: places(&k.read.placed), entries: values(&k.read.entries), track: k.track.clone(), flags: [k.nameless, k.marked, k.moved, k.strict, k.free] }
    }

    fn back(self) -> Kept {
        let [nameless, marked, moved, strict, free] = self.flags;
        Kept { read: Arc::new(Read { rows: self.rows, ids: self.ids, placed: placed(self.placed), entries: entries(self.entries) }), track: self.track, nameless, marked, moved, strict, free }
    }
}

/// What the waypoints' file is to hold (None: there are none).
fn text(tt: &Timetable) -> Option<String> {
    let trips: Vec<Saved> = tt
        .via
        .keys()
        .filter_map(|k| {
            let (b, v, t) = (tt.base.get(k)?, tt.vias(k), tt.trip(k)?);
            (!v.is_empty()).then(|| Saved {
                trip: t.name.clone(),
                vias: v.iter().map(|v| (v.after, v.stop, (!v.is_straight()).then_some((v.path.tile, v.path.id, v.path.path)))).collect(),
                track: tt.track(k).map(|t| values(&t.entries)).unwrap_or_default(),
                stations: b.stations.clone(),
                entries: b.entries.as_deref().map(values),
                hand: b.hand,
                placed: b.placed.as_deref().map(places),
                kept: b.kept.as_ref().map(SavedKept::of),
                links: b.links.iter().map(|((a, z), l)| (*a, *z, l.as_ref().map(|l| (l.length, l.params, l.entries.iter().map(|e| e.values).collect())))).collect(),
                others: b.others.iter().map(|o| SavedOther { trip: o.trip.name.clone(), stations: o.trip.stations.clone(), placed: places(&o.placed), kept: o.kept.as_ref().map(SavedKept::of) }).collect(),
            })
        })
        .collect();
    if trips.is_empty() {
        return None;
    }
    serde_json::to_string(&File { order: tt.order.clone(), trips }).ok()
}

/// Writing the waypoints' file in `dir` (`TTData`), or taking it away with the last of them.
pub(super) fn plan(tt: &Timetable, dir: &Path) -> Option<Op> {
    let p = dir.join(FILE);
    match text(tt) {
        Some(t) => Some(Op::Write(p, t.into_bytes())),
        None => p.is_file().then_some(Op::Remove(p)),
    }
}

impl Timetable {
    /// The waypoints kept beside the map's timetable taken up, of the trips that still go the way
    /// those led them.
    pub(super) fn load_vias(&mut self, dir: &Path) {
        let p = dir.join("TTData").join(FILE);
        let Ok(b) = std::fs::read(&p) else { return };
        let f: File = match serde_json::from_slice(&b) {
            Ok(f) => f,
            Err(e) => {
                log::warn!("timetable: {}: {e}", p.display());
                return;
            }
        };
        let order = self.order.clone();
        let map = |i: f64| super::renumbered(&f.order, i, &order);
        for s in f.trips {
            let k = key(&s.trip);
            let mut led = entries(s.track);
            renumber(&mut led, &map);
            if self.trip(&s.trip).is_none() || self.track(&s.trip).map(|t| same_way(&t.entries, &led)) != Some(true) {
                log::info!("timetable: {} goes another way now, its waypoints are forgotten", s.trip);
                continue;
            }
            let mut b = Base {
                stations: s.stations,
                entries: s.entries.map(entries),
                hand: s.hand,
                placed: s.placed.map(placed),
                kept: s.kept.map(SavedKept::back),
                links: s.links.into_iter().map(|(from_id, to_id, l)| ((from_id, to_id), l.map(|(length, params, e)| StnLink { length, from_id, to_id, params, entries: e.into_iter().map(|values| StnLinkEntry { values }).collect() }))).collect(),
                others: s.others.into_iter().map(|o| Other { trip: Trip { name: o.trip, stations: o.stations, ..Default::default() }, placed: placed(o.placed), kept: o.kept.map(SavedKept::back) }).collect(),
                ..Default::default()
            };
            if f.order != order {
                b.renumber(&map);
            }
            let v: Vec<Via> = s.vias.into_iter().map(|(after, stop, p)| Via { after, stop, path: p.map(|(tile, id, path)| PathKey { tile, id, path }).unwrap_or(STRAIGHT) }).collect();
            self.via.insert(k.clone(), v);
            self.base.insert(k, Arc::new(b));
        }
    }
}
