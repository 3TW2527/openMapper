//! Trips read from their files with `[station]` rows (OMSI's type 1), whatever program made
//! them: they are edited like any other, and what was laid out by hand stays. The track and the
//! rows as read are kept beside the trip: a trip whose way was not touched is written with the
//! very rows it had, and one whose stops or waypoints changed drives its track as before but
//! between the stops where that no longer does ([`mend`]).

use std::sync::Arc;

use glam::DVec3;
use omsi_timetable::{BusStopEntry, TrackEntry};

use super::network::Network;
use super::placed::Placed;
use super::route::{self, Problem, Route, StopOn, Ways};
use super::{key, track_name, Timetable};
use crate::doc::TileKey;

/// How far from a path of the trip's track a stop put in may stand to be served from it (m).
const REACH: f64 = 15.0;

/// A stop that has moved more than this from where its row has it (m) is looked for again.
const MOVED: f64 = 5.0;

/// What the files had.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Read {
    pub rows: Vec<Vec<String>>,
    pub ids: Vec<i64>,
    pub placed: Vec<Placed>,
    pub entries: Vec<TrackEntry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    pub read: Arc<Read>,
    /// The track it drives, where that is not the one of its own name (trips can share one).
    pub track: Option<String>,
    /// Its file names no track.
    pub nameless: bool,
    /// openMapper placed its stops (see [`super::placed::PLACED`]): it follows the roads when
    /// they change.
    pub marked: bool,
    /// Its way was changed since it was read: its rows are made anew.
    pub moved: bool,
    /// Places where its track breaks are mended too, not left as the file has them.
    pub strict: bool,
    /// Its way is found along the roads alone, the track as read forgotten.
    pub free: bool,
}

impl Kept {
    /// Its rows are written as they were read.
    pub(super) fn as_read(&self, stations: &[i64]) -> bool {
        !self.marked && !self.moved && self.read.ids == stations
    }

    /// The rows of stop `old` name it as it is now.
    pub(super) fn rename(&mut self, old: &BusStopEntry, new: &BusStopEntry) {
        let id = new.object_id;
        if !self.read.ids.contains(&id) {
            return;
        }
        for r in Arc::make_mut(&mut self.read).rows.iter_mut().filter(|r| r[0].trim().parse() == Ok(id)) {
            if old.name.trim() != new.name.trim() {
                r[2] = new.name.trim().to_string();
            }
            if old.group != new.group {
                r[3] = new.group.to_string();
            }
        }
    }

    /// The tile indices of what was read, counted by `map`: whether its rows changed.
    pub(super) fn renumber(&mut self, map: &impl Fn(f64) -> f64) -> bool {
        let row = |r: &[String]| r[3].trim().parse::<f64>().ok().filter(|i| map(*i) != *i).map(map);
        let rows = self.read.rows.iter().any(|r| row(r).is_some());
        if rows {
            for r in &mut Arc::make_mut(&mut self.read).rows {
                if let Some(i) = row(r) {
                    r[3] = format!("{}", i as i64);
                }
            }
        }
        if self.read.entries.iter().any(|e| e.values.get(2).is_some_and(|i| map(*i) != *i)) {
            super::via::renumber(&mut Arc::make_mut(&mut self.read).entries, map);
        }
        rows
    }
}

impl Timetable {
    /// The name of the track trip `name` drives.
    pub fn track_of<'a>(&'a self, name: &'a str) -> &'a str {
        self.kept.get(&key(name)).and_then(|k| k.track.as_deref()).unwrap_or(name)
    }

    /// The trip is one read from its file that openMapper did not make: its way is only
    /// touched when the trip is edited.
    pub fn authored(&self, name: &str) -> bool {
        self.kept.get(&key(name)).is_some_and(|k| !k.marked && !k.strict && !k.free)
    }

    /// The trip drives the track its file has, not changed since.
    pub fn on_own_track(&self, name: &str) -> bool {
        self.kept.get(&key(name)).is_some_and(|k| !k.moved)
    }

    /// The tracks of the trips not changed since they were read, as they are now (after the
    /// tracks were read).
    pub(crate) fn keep_tracks(&mut self) {
        let tracks: std::collections::HashMap<String, &Vec<TrackEntry>> = self.tracks.iter().map(|t| (key(&track_name(t)), &t.entries)).collect();
        for (name, k) in self.kept.iter_mut().filter(|(_, k)| !k.moved) {
            let entries = tracks.get(&key(k.track.as_deref().unwrap_or(name))).map(|e| (*e).clone()).unwrap_or_default();
            if k.read.entries != entries {
                Arc::make_mut(&mut k.read).entries = entries;
            }
        }
    }

    /// Mend the trip's way where its track breaks or names a path no longer on the map; the
    /// rest of it stays.
    pub fn mend_way(&mut self, name: &str) {
        if let Some(k) = self.kept.get_mut(&key(name)) {
            k.strict = true;
            self.touch_route(name);
        }
    }

    /// The other trips that drive the track trip `name` drives.
    pub fn sharers(&self, name: &str) -> Vec<String> {
        if self.track(name).is_none() {
            return Vec::new();
        }
        let track = self.track_of(name);
        self.trips.iter().filter(|t| !t.name.eq_ignore_ascii_case(name) && self.placed.contains_key(&key(&t.name)) && self.track_of(&t.name).eq_ignore_ascii_case(track)).map(|t| t.name.clone()).collect()
    }

    /// Trip `name` drives track `track` from now on.
    pub(crate) fn drive(&mut self, name: &str, track: &str) {
        let own = track.eq_ignore_ascii_case(name);
        let k = self.kept.entry(key(name)).or_insert_with(|| Kept { marked: true, ..Default::default() });
        k.track = (!own).then(|| track.to_string());
        k.nameless = false;
        self.base_drives(name, (!own).then(|| track.to_string()));
        self.touch_trip(name);
    }

    /// A name for a track of trip `name`'s own that no file has yet.
    pub fn free_track_name(&self, name: &str) -> String {
        self.unique(name, |t, n| !t.track_name_free(name, n))
    }

    /// No track is called `new`, and no trip but `name` (its track would be).
    fn track_name_free(&self, name: &str, new: &str) -> bool {
        !self.tracks.iter().any(|t| track_name(t).eq_ignore_ascii_case(new)) && !self.trips.iter().any(|t| t.name.eq_ignore_ascii_case(new) && !t.name.eq_ignore_ascii_case(name))
    }

    /// Trip `name` gets a copy of the track it drives, called `new`; the others keep theirs.
    /// None: the name is taken or no file name.
    pub fn copy_track(&mut self, name: &str, new: &str) -> Option<String> {
        let new = new.trim();
        if new.is_empty() || !super::valid_file_name(new) || !self.track_name_free(name, new) {
            return None;
        }
        let entries = self.track(name)?.entries.clone();
        let hand = self.by_hand(name);
        self.tracks.push(omsi_timetable::Track { path: format!("{new}.ttr").into(), entries });
        self.touch_track(new);
        self.drive(name, new);
        if hand {
            self.hand.insert(key(new));
        }
        Some(new.to_string())
    }

    /// Track `track` counts as picked by hand, or not.
    pub fn set_track_by_hand(&mut self, track: &str, on: bool) {
        if on {
            self.hand.insert(key(track));
        } else {
            self.hand.remove(&key(track));
        }
    }

    /// The track of trip `name` was changed for all that drive it (`was`: its paths before):
    /// the stops of the others are put where they lie on it now. A trip with a stop it no
    /// longer passes keeps the track as it was, as one of its own: the names of those.
    pub fn follow(&mut self, net: &Network, order: &[TileKey], name: &str, was: &[TrackEntry], left_hand: bool, mut pos: impl FnMut(i64) -> Option<DVec3>) -> Vec<String> {
        let Some(now) = self.track(name).map(|t| t.entries.clone()).filter(|n| n != was) else { return Vec::new() };
        let lanes = super::way::lanes_of_track(net, &now, order);
        let hand = self.by_hand(name);
        let mut left = Vec::new();
        for s in self.sharers(name) {
            if self.sharer_back(name, &s, &now) {
                continue;
            }
            let Some(trip) = self.trip(&s).cloned() else { continue };
            let before = self.placed.get(&key(&s)).cloned().unwrap_or_default();
            let stand: Vec<Option<DVec3>> = trip.stations.iter().map(|id| pos(*id)).collect();
            let there = (before.len() == stand.len() && !before.is_empty()).then(|| carried(net, &before, was, &now, &lanes, &stand, left_hand)).flatten();
            let rows = there.and_then(|p| {
                self.placed.insert(key(&s), p.clone());
                super::placed::rows(self, &trip).map(|r| (p, r))
            });
            match rows {
                Some((placed, rows)) => {
                    if let Some(k) = self.kept.get_mut(&key(&s)) {
                        k.read = Arc::new(Read { rows, ids: trip.stations.clone(), placed, entries: now.clone() });
                        (k.moved, k.free) = (false, false);
                    }
                    // (the way they led is in the track, or led another way now)
                    self.forget_vias(&s);
                    self.touch_trip(&s);
                }
                None => {
                    self.placed.insert(key(&s), before);
                    let own = self.free_track_name(&s);
                    self.tracks.push(omsi_timetable::Track { path: format!("{own}.ttr").into(), entries: was.to_vec() });
                    self.touch_track(&own);
                    self.drive(&s, &own);
                    if hand {
                        self.hand.insert(key(&own));
                    }
                    left.push(s);
                }
            }
        }
        left
    }

    /// The rows kept as read follow a stop renamed or moved to another tile.
    pub(super) fn rows_follow(&mut self, old: &BusStopEntry, new: &BusStopEntry) {
        let id = new.object_id;
        let mut touched = Vec::new();
        for (name, k) in self.kept.iter_mut().filter(|(_, k)| k.read.ids.contains(&id)) {
            let stale = |r: &[String]| r[0].trim().parse() == Ok(id) && ((old.name.trim() != new.name.trim() && r[2].trim() != new.name.trim()) || (old.group != new.group && r[3].trim().parse() != Ok(new.group)));
            if !k.read.rows.iter().any(|r| stale(r)) {
                continue;
            }
            k.rename(old, new);
            touched.push(format!("{name}.ttp"));
        }
        self.changed.extend(touched);
        self.vias_follow(old, new);
    }

    /// The tile indices of what was read, counted by `map`.
    pub(super) fn renumber_kept(&mut self, map: impl Fn(f64) -> f64) {
        let touched: Vec<String> = self.kept.iter_mut().filter_map(|(name, k)| k.renumber(&map).then(|| format!("{name}.ttp"))).collect();
        self.changed.extend(touched);
    }
}

/// Where stops placed on the track `was` lie now that it is `now` (`lanes`: its lanes): on the
/// paths before and after the part that changed as they did, within it on the same path or one
/// that passes them. None when the track does not pass one of them.
fn carried(net: &Network, placed: &[Placed], was: &[TrackEntry], now: &[TrackEntry], lanes: &[Option<usize>], stand: &[Option<DVec3>], left_hand: bool) -> Option<Vec<Placed>> {
    let same = |a: &TrackEntry, b: &TrackEntry| a.values.iter().take(3).eq(b.values.iter().take(3));
    let head = was.iter().zip(now).take_while(|(a, b)| same(a, b)).count();
    let tail = was[head..].iter().rev().zip(now[head..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    let mut out: Vec<Option<Placed>> = placed
        .iter()
        .map(|p| match p.entry {
            e if e < head => Some(p.clone()),
            e if e >= was.len() - tail => Some(Placed { entry: e + now.len() - was.len(), ..p.clone() }),
            _ => None,
        })
        .collect();
    for i in 0..out.len() {
        if out[i].is_some() {
            continue;
        }
        let (lo, lo_at) = out[..i].iter().rev().flatten().next().map(|p| (p.entry, p.along)).unwrap_or((0, f64::MIN));
        let (hi, hi_at) = out[i + 1..].iter().flatten().next().map(|p| (p.entry, p.along)).unwrap_or((now.len().checked_sub(1)?, f64::MAX));
        let fits = |entry: usize, along: f64| (entry > lo || along >= lo_at) && (entry < hi || along <= hi_at);
        let old = was.get(placed[i].entry)?;
        if let Some(entry) = (lo..=hi).find(|&e| same(&now[e], old) && fits(e, placed[i].along)) {
            out[i] = Some(Placed { entry, ..placed[i].clone() });
            continue;
        }
        let q = stand[i]?.truncate();
        let near = (lo..=hi)
            .filter_map(|e| {
                let (along, off, right) = net.lanes[lanes[e]?].project(q);
                (off <= REACH && right != left_hand && fits(e, along)).then_some((e, along, off, right))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))?;
        out[i] = Some(Placed { entry: near.0, off: if near.3 { near.2 } else { -near.2 }, along: near.1 });
    }
    out.into_iter().collect()
}

/// Which of `old` each of `new` is, both in order (the longest such pairing).
pub(super) fn paired(old: &[i64], new: &[i64]) -> Vec<Option<usize>> {
    let (n, m) = (old.len(), new.len());
    let mut len = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            len[i][j] = if old[i] == new[j] { len[i + 1][j + 1] + 1 } else { len[i + 1][j].max(len[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = vec![None; m];
    while i < n && j < m {
        if old[i] == new[j] {
            out[j] = Some(i);
            i += 1;
            j += 1;
        } else if len[i + 1][j] >= len[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// A stop on the track as read: the entry, and where on its lane.
#[derive(Clone, Copy)]
struct At {
    entry: usize,
    on: StopOn,
}

/// The way of trip `name` with what it had when it was read (None: a trip made here, one picked
/// by hand, or one to be found along the roads alone).
pub fn way(net: &Network, tt: &Timetable, name: &str, order: &[TileKey], positions: &[Option<DVec3>], left_hand: bool) -> Option<Route> {
    let k = tt.kept.get(&key(name)).filter(|k| !k.free && !k.read.entries.is_empty())?;
    if tt.by_hand(name) || positions.len() < 2 {
        return None;
    }
    let trip = tt.trip(name)?;
    let track = super::way::lanes_of_track(net, &k.read.entries, order);
    track.iter().any(|l| l.is_some()).then(|| mend(net, &track, &k.read, &trip.stations, positions, left_hand, k.marked || k.strict, !tt.sharers(name).is_empty()))
}

/// The way through `stations` along the track as read (`track`: its lanes, None where the map
/// has no such path), found anew only between stops where it does not serve: a stop put in off
/// it, a path gone (`strict`: a place where it breaks, too). `whole`: it runs on
/// before the first stop and after the last as the track does, other trips driving that.
#[allow(clippy::too_many_arguments)]
pub fn mend(net: &Network, track: &[Option<usize>], read: &Read, stations: &[i64], positions: &[Option<DVec3>], left_hand: bool, strict: bool, whole: bool) -> Route {
    let n = stations.len();
    let rail = track.iter().flatten().filter(|l| net.lanes[**l].rail).count() * 2 > track.iter().flatten().count();
    let ways = if rail { Ways::Rail } else { Ways::Road };
    let mut r = Route { ways: Some(ways), ..Default::default() };
    if n < 2 {
        return r;
    }
    let pairs = paired(&read.ids, stations);
    let mut at: Vec<Option<At>> = vec![None; n];
    // the stops it had, where its rows have them
    let mut from = (0usize, f64::MIN);
    // (rows that belong to another track than the one driven say nothing)
    let (mut there, mut elsewhere) = (0, 0);
    for i in 0..n {
        let (Some(p), Some(q)) = (pairs[i].and_then(|j| read.placed.get(j)), positions[i]) else { continue };
        let Some(&Some(lane)) = track.get(p.entry) else { continue };
        if net.lanes[lane].project(q.truncate()).1 > REACH.max(p.off.abs() + MOVED) {
            elsewhere += 1;
        } else {
            there += 1;
        }
    }
    let rows_hold = there >= elsewhere;
    for i in (0..n).filter(|_| rows_hold) {
        let Some(p) = pairs[i].and_then(|j| read.placed.get(j)) else { continue };
        let Some(&Some(lane)) = track.get(p.entry) else { continue };
        let l = &net.lanes[lane];
        let on = match positions[i] {
            Some(q) => {
                let (along, off, right) = l.project(q.truncate());
                // (moved away since: looked for again below)
                if off > REACH.max(p.off.abs() + MOVED) {
                    continue;
                }
                StopOn { lane, along, off, right }
            }
            None => StopOn { lane, along: p.along.clamp(0.0, l.length()), off: p.off.abs(), right: p.off >= 0.0 },
        };
        if (p.entry, on.along) < from {
            continue;
        }
        from = (p.entry, on.along);
        at[i] = Some(At { entry: p.entry, on });
    }
    // the others where the track passes them, between those beside them
    for i in 0..n {
        let (None, Some(q)) = (at[i], positions[i]) else { continue };
        let (lo, lo_at) = at[..i].iter().rev().flatten().next().map(|a| (a.entry, a.on.along)).unwrap_or((0, f64::MIN));
        let (hi, hi_at) = at[i + 1..].iter().flatten().next().map(|a| (a.entry, a.on.along)).unwrap_or((track.len().saturating_sub(1), f64::MAX));
        for entry in lo..=hi {
            let Some(&Some(lane)) = track.get(entry) else { continue };
            let (along, off, right) = net.lanes[lane].project(q.truncate());
            if off > REACH || right == left_hand || (entry == lo && along < lo_at) || (entry == hi && along > hi_at) {
                continue;
            }
            if at[i].is_none_or(|a| off < a.on.off) {
                at[i] = Some(At { entry, on: StopOn { lane, along, off, right } });
            }
        }
    }
    // (a path the map does not have is led over from the one before it to the one after: the
    // rest of the stretch stays as it was)
    let lanes_between = |a: usize, b: usize| -> Option<Vec<usize>> {
        let mut out: Vec<usize> = Vec::new();
        let mut hole = false;
        for l in track.get(a..=b)? {
            match (l, out.last()) {
                (None, None) => return None,
                (None, _) => hole = true,
                (Some(l), Some(&from)) if hole => {
                    out.extend(route::bridge(net, from, *l)?);
                    out.push(*l);
                    hole = false;
                }
                (Some(l), _) => out.push(*l),
            }
        }
        (!hole).then_some(out)
    };
    let legs: Vec<Option<Vec<usize>>> = (0..n - 1)
        .map(|i| {
            let (a, b) = (at[i]?, at[i + 1]?);
            lanes_between(a.entry, b.entry).filter(|l| !strict || super::way::gaps(net, l).is_empty())
        })
        .collect();
    // (the way may run on before the first stop, as the file had it)
    if let Some(a) = at[0].filter(|a| a.entry > 0 && (whole || pairs[0] == Some(0))) {
        r.lanes.extend(lanes_between(0, a.entry - 1).unwrap_or_default());
    }
    let mut i = 0;
    while i + 1 < n {
        if let (Some(l), Some(a), Some(b)) = (&legs[i], at[i], at[i + 1]) {
            if i == 0 {
                r.lanes.push(l[0]);
                r.stops.push((r.lanes.len() - 1, a.on));
            }
            r.lanes.extend(&l[1..]);
            r.stops.push((r.lanes.len() - 1, b.on));
            r.legs.push(super::way::metres(net, l, a.on.along, b.on.along));
            if l.iter().any(|x| net.lanes[*x].against) {
                r.against.push(i);
            }
            i += 1;
            continue;
        }
        // the stops up to the next stretch that serves
        let mut e = i + 1;
        while e + 1 < n && legs[e].is_none() {
            e += 1;
        }
        let pos: Vec<Option<DVec3>> = (i..=e).map(|k| positions[k].or_else(|| at[k].map(|a| net.lanes[a.on.lane].point_at(a.on.along)))).collect();
        let mut pins: Vec<Option<StopOn>> = (i..=e).map(|k| at[k].map(|a| a.on)).collect();
        let mut s = route::find_pinned(net, &pos, left_hand, ways, &[], &pins);
        if !s.ok() {
            // (free to stand on another lane where no stretch kept depends on it)
            let last = pins.len() - 1;
            for (k, p) in pins.iter_mut().enumerate() {
                if !(k == 0 && i > 0) && !(k == last && e + 1 < n) {
                    *p = None;
                }
            }
            s = route::find_pinned(net, &pos, left_hand, ways, &[], &pins);
        }
        let join = i > 0;
        if i == 0 && at[0].is_some_and(|a| s.lanes.first() != Some(&a.on.lane)) {
            r.lanes.clear();
        }
        let base = if join { r.lanes.len() - 1 } else { r.lanes.len() };
        r.lanes.extend(s.lanes.iter().skip(join as usize));
        r.stops.extend(s.stops.iter().skip(join as usize).map(|&(k, on)| (k + base, on)));
        r.legs.extend(&s.legs);
        r.against.extend(s.against.iter().map(|k| k + i));
        if !s.ok() {
            r.problems.extend(s.problems.into_iter().map(|p| match p {
                Problem::NoObject(k) => Problem::NoObject(k + i),
                Problem::NoRoad(k) => Problem::NoRoad(k + i),
                Problem::NoWay(k) => Problem::NoWay(k + i),
                Problem::OffWay(k) => Problem::OffWay(k + i),
            }));
            return r;
        }
        i = e;
    }
    // (and on after the last)
    if let Some(a) = at[n - 1].filter(|a| (whole || pairs[n - 1].is_some_and(|j| j + 1 == read.ids.len())) && r.lanes.last() == Some(&a.on.lane)) {
        if a.entry + 1 < track.len() {
            r.lanes.extend(lanes_between(a.entry + 1, track.len() - 1).unwrap_or_default());
        }
    }
    r
}
