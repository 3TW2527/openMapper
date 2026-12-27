//! A trip's way between its stops over the map's lanes, and the track (`.ttr`) and station
//! links (`StnLinks.cfg`) OMSI 2 and openOMSI drive it by.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use glam::DVec3;
use omsi_timetable::{StnLink, StnLinkEntry, TrackEntry};

use super::network::{Lane, Network};
use super::placed::Placed;
use crate::doc::TileKey;

/// How far from a lane a stop may stand to be served from it (m).
const REACH: f64 = 15.0;
/// What a lane with the stop on its left (the other side of the road) costs more (m).
const WRONG_SIDE: f64 = 25.0;
/// Lanes a stop is tried on.
const CANDIDATES: usize = 4;
/// What changing to the lane beside costs (m).
pub(crate) const LANE_CHANGE: f64 = 15.0;
/// What driving a path against its direction costs: so many times its length and more.
const AGAINST_FACTOR: f64 = 4.0;
const AGAINST: f64 = 150.0;

/// What a trip drives on: the roads' car lanes (a bus) or the tracks (a tram, a train).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ways {
    Road,
    Rail,
}

impl Ways {
    fn rail(self) -> bool {
        self == Ways::Rail
    }
}

/// Where a stop lies on a lane.
#[derive(Debug, Clone, Copy)]
pub struct StopOn {
    pub lane: usize,
    pub along: f64,
    pub off: f64,
    /// It stands on the right of the way traffic drives.
    pub right: bool,
}

/// The way of a trip.
#[derive(Debug, Clone, Default)]
pub struct Route {
    /// The lanes from the first stop's to the last stop's.
    pub lanes: Vec<usize>,
    /// Each stop: where on `lanes` (index) and the lane.
    pub stops: Vec<(usize, StopOn)>,
    /// Each leg's length (m).
    pub legs: Vec<f64>,
    /// Problems: stops beside no road, legs without a way.
    pub problems: Vec<Problem>,
    /// Legs that drive a one-way path against its direction (as OMSI's buses do, but a
    /// sign the path was laid the wrong way).
    pub against: Vec<usize>,
    /// What it drives on.
    pub ways: Option<Ways>,
    /// Its paths were picked by hand: the way runs on all of them, before the first stop
    /// and after the last as well.
    pub by_hand: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// The stop (its place in the trip) has no object on the map.
    NoObject(usize),
    /// No car lane (a rail trip: no track) runs within reach of the stop.
    NoRoad(usize),
    /// No way from this stop to the next.
    NoWay(usize),
    /// The way picked by hand does not pass the stop (after the one before).
    OffWay(usize),
}

impl Route {
    pub fn ok(&self) -> bool {
        self.problems.is_empty() && !self.lanes.is_empty()
    }

    pub fn length(&self) -> f64 {
        self.legs.iter().sum()
    }

    /// The route's line in the world, from the first stop to the last (for the view).
    pub fn polyline(&self, net: &Network) -> Vec<DVec3> {
        let mut out = Vec::new();
        if self.by_hand {
            for (i, &l) in self.lanes.iter().enumerate() {
                // (a lane left at its start for the one beside it is not driven)
                if self.lanes.get(i + 1).is_some_and(|&n| super::way::beside(net, l, n)) {
                    continue;
                }
                out.extend(net.lanes[l].pts.iter().copied());
            }
            return out;
        }
        let (first, last) = match (self.stops.first(), self.stops.last()) {
            (Some(a), Some(b)) => (*a, *b),
            _ => return out,
        };
        let mut carry = None;
        for (i, &l) in self.lanes.iter().enumerate() {
            let lane = &net.lanes[l];
            // (a lane changed off at its start is not driven)
            if i != last.0 && self.lanes.get(i + 1).map(|n| lane.side.contains(n)).unwrap_or(false) {
                if i == first.0 {
                    carry = Some(first.1.along);
                }
                continue;
            }
            let s0 = if i == first.0 { first.1.along } else { carry.take().unwrap_or(0.0) };
            let s1 = if i == last.0 { last.1.along } else { lane.length() };
            out.push(lane.point_at(s0));
            for (p, a) in lane.pts.iter().zip(&lane.along) {
                if *a > s0 && *a < s1 {
                    out.push(*p);
                }
            }
            out.push(lane.point_at(s1));
        }
        out
    }

    /// The track entries: id, path index, tile index, OMSI's internal path number, length, 0.
    pub fn track(&self, net: &Network, order: &[TileKey]) -> Vec<TrackEntry> {
        self.lanes.iter().map(|&l| entry_values(&net.lanes[l], order, false)).map(|values| TrackEntry { values }).collect()
    }

    /// Where the stops lie on [`Self::track`].
    pub fn placed(&self) -> Vec<Placed> {
        self.stops.iter().map(|&(entry, s)| Placed { entry, off: if s.right { s.off } else { -s.off }, along: s.along }).collect()
    }

    /// A station link per leg (from stop object to stop object).
    pub fn links(&self, net: &Network, order: &[TileKey], ids: &[i64]) -> Vec<StnLink> {
        let mut out = Vec::new();
        for (k, w) in self.stops.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            let entries: Vec<StnLinkEntry> = self.lanes[a.0..=b.0]
                .iter()
                .map(|&l| {
                    let v = entry_values(&net.lanes[l], order, true);
                    StnLinkEntry { values: [v[0], v[1], v[2], v[3], v[4], v[5], v[6]] }
                })
                .collect();
            let n = entries.len();
            out.push(StnLink {
                length: sig3(self.legs.get(k).copied().unwrap_or(0.0)),
                from_id: ids[k],
                to_id: ids[k + 1],
                // the stops' distances off the path and along it, a flag, the last entry
                params: [sig3(a.1.off), sig3(b.1.off), sig3(a.1.along), sig3(b.1.along), 0.0, n.saturating_sub(1) as f64],
                entries,
            });
        }
        out
    }
}

/// The trips whose saved way no longer fits the roads: a lane their track (or, without
/// one, a station link between their stops) names is gone from the map (`on_map`: the
/// IDCodes it has), or on a tile `changed` (indices into `order`) no longer as long as the
/// file says (a road cut by a new junction, moved or deleted). Their ways are to be found again; the others' files stay as they are,
/// and so do those of trips on lanes the network does not hold.
pub fn stale_trips(tt: &super::Timetable, net: &Network, order: &[TileKey], on_map: &std::collections::HashSet<i64>, changed: &std::collections::HashSet<usize>) -> Vec<String> {
    // (tile index, IDCode, path) -> the length the map gives it now
    let mut now: std::collections::HashMap<(usize, i64, usize), f64> = std::collections::HashMap::new();
    for l in &net.lanes {
        if let Some(i) = order.iter().position(|t| *t == l.key.tile) {
            now.insert((i, l.key.id, l.key.path), sig3(l.file_length));
        }
    }
    #[derive(PartialEq)]
    enum Fit {
        Ok,
        Broken,
        Foreign,
    }
    let fit = |id: f64, path: f64, tile: f64, len: f64| match now.get(&(tile as usize, id as i64, path as usize)) {
        // (0: a length the file does not keep, as many of the stock maps' links; within 2 %:
        // three digits kept, a world map's tiles scaled to the grid. A road cut or moved
        // changes it by far more)
        Some(n) if len == 0.0 || (n - len).abs() <= (len.abs() * 0.02).max(0.11) => Fit::Ok,
        Some(_) if changed.contains(&(tile as usize)) => Fit::Broken,
        Some(_) => Fit::Ok,
        None if on_map.contains(&(id as i64)) => Fit::Foreign,
        None => Fit::Broken,
    };
    let mut out = Vec::new();
    // (one another program made is not touched behind the mapper's back)
    for trip in tt.trips.iter().filter(|t| !tt.authored(&t.name)) {
        let fits: Vec<Fit> = match tt.track(&trip.name) {
            Some(t) => t.entries.iter().filter_map(|e| match e.values[..] {
                [id, path, tile, _, len, ..] => Some(fit(id, path, tile, len)),
                _ => None,
            }).collect(),
            None => trip.stations.windows(2).flat_map(|w| tt.links.iter().filter(move |l| l.from_id == w[0] && l.to_id == w[1])).flat_map(|l| l.entries.iter().map(|e| fit(e.values[0], e.values[1], e.values[2], e.values[3]))).collect(),
        };
        if fits.contains(&Fit::Broken) && !fits.contains(&Fit::Foreign) {
            out.push(trip.name.clone());
        }
    }
    out
}

/// Three significant digits, as OMSI writes the lengths of tracks and links (19.853 m: 19.9).
pub fn sig3(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return 0.0;
    }
    let p = 10f64.powi(2 - v.abs().log10().floor() as i32);
    (v * p).round() / p
}

fn entry_values(l: &Lane, order: &[TileKey], link: bool) -> Vec<f64> {
    let tile = order.iter().position(|t| *t == l.key.tile).unwrap_or(0) as f64;
    let len = sig3(l.file_length);
    if link {
        vec![l.key.id as f64, l.key.path as f64, tile, len, -1.0, 0.0, 0.0]
    } else {
        vec![l.key.id as f64, l.key.path as f64, tile, l.internal as f64, len, 0.0]
    }
}

/// The lanes (or tracks) a stop at `p` could be served from, best first (scored by the
/// distance and by which side of the road it stands on).
pub fn candidates(net: &Network, p: DVec3, left_hand: bool, ways: Ways) -> Vec<(StopOn, f64)> {
    let mut c: Vec<(StopOn, f64)> = Vec::new();
    for (i, l) in net.lanes.iter().enumerate().filter(|(_, l)| l.rail == ways.rail()) {
        let (lo, hi) = bounds(l);
        if p.x < lo.x - REACH || p.y < lo.y - REACH || p.x > hi.x + REACH || p.y > hi.y + REACH {
            continue;
        }
        let (along, off, right) = l.project(p.truncate());
        if off > REACH {
            continue;
        }
        let score = off + if right != left_hand { 0.0 } else { WRONG_SIDE } + if l.against { AGAINST } else { 0.0 };
        c.push((StopOn { lane: i, along, off, right }, score));
    }
    c.sort_by(|a, b| a.1.total_cmp(&b.1));
    c.truncate(CANDIDATES);
    c
}

fn bounds(l: &Lane) -> (DVec3, DVec3) {
    let mut lo = l.pts[0];
    let mut hi = l.pts[0];
    for p in &l.pts {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    (lo, hi)
}

/// What driving `len` metres of a lane costs the search.
fn cost(l: &Lane, len: f64) -> f64 {
    if l.against {
        len * AGAINST_FACTOR + AGAINST
    } else {
        len
    }
}

#[derive(PartialEq)]
struct Node(f64, usize);
impl Eq for Node {}
impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0)
    }
}

/// How a lane's start is reached: the cost, the lane before and the metres driven.
#[derive(Clone, Copy)]
struct Reach {
    cost: f64,
    prev: usize,
    metres: f64,
}

/// The cheapest ways from `from` (left at `along`) to the start of every lane within `max`
/// metres, on along the lanes or across to the lane beside.
fn search(net: &Network, from: usize, along: f64, max: f64) -> HashMap<usize, Reach> {
    let mut best: HashMap<usize, Reach> = HashMap::new();
    let mut heap = BinaryHeap::new();
    let offer = |best: &mut HashMap<usize, Reach>, heap: &mut BinaryHeap<Node>, l: usize, r: Reach| {
        if best.get(&l).map(|b| r.cost < b.cost).unwrap_or(true) {
            best.insert(l, r);
            heap.push(Node(r.cost, l));
        }
    };
    let a = &net.lanes[from];
    let rest = a.length() - along;
    for &n in &a.next {
        offer(&mut best, &mut heap, n, Reach { cost: cost(a, rest), prev: from, metres: rest });
    }
    // (across at the stop: the lane beside, as if its start lay `along` back)
    for &n in &a.side {
        offer(&mut best, &mut heap, n, Reach { cost: LANE_CHANGE - along, prev: from, metres: -along });
    }
    let mut done: std::collections::HashSet<usize> = std::collections::HashSet::new();
    while let Some(Node(_, l)) = heap.pop() {
        if !done.insert(l) {
            continue;
        }
        let r = best[&l];
        let lane = &net.lanes[l];
        let m2 = r.metres + lane.length();
        if m2 > max {
            continue;
        }
        let c2 = r.cost + cost(lane, lane.length());
        for &n in &lane.next {
            offer(&mut best, &mut heap, n, Reach { cost: c2, prev: l, metres: m2 });
        }
        if !lane.against {
            for &n in &lane.side {
                offer(&mut best, &mut heap, n, Reach { cost: r.cost + LANE_CHANGE, prev: l, metres: r.metres });
            }
        }
    }
    best
}

/// The lanes from `a` to `b` (both in) along a search from `a`.
fn way(found: &HashMap<usize, Reach>, a: usize, b: usize) -> Vec<usize> {
    // (at least one step back: a way round the block onto the lane it started on)
    let mut out = vec![b];
    let mut at = b;
    loop {
        let Some(&Reach { prev, .. }) = found.get(&at) else { break };
        out.push(prev);
        at = prev;
        if at == a || out.len() > 100_000 {
            break;
        }
    }
    out.reverse();
    out
}

/// The lanes that lead from the end of `a` to the start of `b` (neither in), where a track has a
/// path the map does not: a short way over the hole, None where only a way round would do.
pub fn bridge(net: &Network, a: usize, b: usize) -> Option<Vec<usize>> {
    let (la, lb) = (&net.lanes[a], &net.lanes[b]);
    if la.next.contains(&b) || super::way::beside(net, a, b) {
        return Some(Vec::new());
    }
    let max = (lb.pts[0] - *la.pts.last()?).truncate().length() * 1.5 + 50.0;
    // (from its start, so that a change to the lane beside is not a way back)
    let found = search(net, a, 0.0, la.length() + max);
    found.get(&b).filter(|r| r.metres <= la.length() + max)?;
    let w = way(&found, a, b);
    Some(w[1..w.len() - 1].to_vec())
}

/// The way through the stops at `positions` (None: no such object) on `ways`, or, not
/// given, on the roads or the tracks: on those the trip can drive, and where it can drive on
/// both, on those its stops stand nearer (a tram's stop stands at its track, a bus's at the
/// kerb).
pub fn find(net: &Network, positions: &[Option<DVec3>], left_hand: bool, ways: Option<Ways>) -> Route {
    find_via(net, positions, left_hand, ways, &[])
}

/// As [`find`], the way taking the paths `vias` as well: after which stop (in order), and the
/// lanes along the path (one of them is driven).
pub fn find_via(net: &Network, positions: &[Option<DVec3>], left_hand: bool, ways: Option<Ways>, vias: &[(usize, Vec<usize>)]) -> Route {
    // (a waypoint says itself what is driven on)
    let ways = ways.or_else(|| vias.first().and_then(|v| v.1.first()).map(|&l| if net.lanes[l].rail { Ways::Rail } else { Ways::Road }));
    if let Some(w) = ways {
        return find_on(net, positions, left_hand, w, vias, &[]);
    }
    let road = find_on(net, positions, left_hand, Ways::Road, vias, &[]);
    if !net.lanes.iter().any(|l| l.rail) {
        return road;
    }
    let rail = find_on(net, positions, left_hand, Ways::Rail, vias, &[]);
    let off = |r: &Route| r.stops.iter().map(|s| s.1.off).sum::<f64>();
    let no_road = |r: &Route| r.problems.iter().any(|p| matches!(p, Problem::NoRoad(_)));
    match (road.ok(), rail.ok()) {
        (true, true) if off(&rail) < off(&road) => rail,
        (true, _) => road,
        (false, true) => rail,
        // (neither: what keeps the one that came further, the tracks where every stop has one
        // beside it and some stop no lane)
        (false, false) if !no_road(&rail) && no_road(&road) => rail,
        (false, false) => road,
    }
}

/// As [`find_via`] on `ways`, a stop with a place in `pins` served there and nowhere else.
pub fn find_pinned(net: &Network, positions: &[Option<DVec3>], left_hand: bool, ways: Ways, vias: &[(usize, Vec<usize>)], pins: &[Option<StopOn>]) -> Route {
    find_on(net, positions, left_hand, ways, vias, pins)
}

/// A new trip of `line` through the map's stops `stops` (IDCodes, in order), its way found
/// along the lanes and kept with it: the trip's name, and the way's length (m) or, when no
/// way was found, the problems (the trip is kept, to be routed again in the Lines window).
pub fn add_trip(doc: &mut crate::doc::Document, files: &mut super::network::Files, net: &Network, line: &str, name: &str, stops: &[i64]) -> (String, Result<f64, Vec<Problem>>) {
    let trip = doc.timetable.add_trip(line, name, stops.to_vec());
    let pos: Vec<Option<DVec3>> = stops.iter().map(|id| super::stop_world(doc, files, *id)).collect();
    let r = find(net, &pos, doc.global.left_hand_traffic, None);
    if !r.ok() {
        return (trip, Err(r.problems));
    }
    let (track, links, placed) = (r.track(net, &doc.order), r.links(net, &doc.order, stops), r.placed());
    let tt = &mut doc.timetable;
    tt.set_route(&trip, track, links, placed);
    tt.reroute.remove(&trip.to_lowercase());
    (trip, Ok(r.length()))
}

/// What the trip `name`'s saved way drives on (its track, or the station links between its
/// stops), as the network holds those paths: a trip found on the tracks is found there again.
pub fn ways_of(tt: &super::Timetable, name: &str, net: &Network, order: &[TileKey]) -> Option<Ways> {
    let trip = tt.trip(name)?;
    let paths: Vec<(f64, f64, f64)> = match tt.track(name) {
        Some(t) => t.entries.iter().filter_map(|e| match e.values[..] {
            [id, path, tile, ..] => Some((id, path, tile)),
            _ => None,
        }).collect(),
        None => trip.stations.windows(2).flat_map(|w| tt.links.iter().filter(move |l| l.from_id == w[0] && l.to_id == w[1])).flat_map(|l| l.entries.iter().map(|e| (e.values[0], e.values[1], e.values[2]))).collect(),
    };
    let (mut road, mut rail) = (0, 0);
    for (id, path, tile) in paths {
        let Some(tile) = order.get(tile as usize) else { continue };
        let key = super::network::PathKey { tile: *tile, id: id as i64, path: path as usize };
        match net.by_key.get(&key).and_then(|l| l.first()).map(|&l| net.lanes[l].rail) {
            Some(true) => rail += 1,
            Some(false) => road += 1,
            None => {}
        }
    }
    match (road, rail) {
        (0, 0) => None,
        (a, b) if b > a => Some(Ways::Rail),
        _ => Some(Ways::Road),
    }
}

/// What the way goes through: a stop (its place in the trip) on one of the lanes beside it, or
/// a waypoint, one of a path's lanes.
struct Point {
    /// The stop, or the stop before the waypoint.
    stop: usize,
    via: bool,
    at: DVec3,
    cands: Vec<(StopOn, f64)>,
}

/// How a point's candidate is reached best: the cost, the candidate of the point before, the
/// metres from it, and where along the lane the way goes on from (a waypoint's lane is driven
/// from its start, or from the stop on it).
#[derive(Clone, Copy)]
struct Best {
    cost: f64,
    prev: usize,
    leg: f64,
    along: f64,
}

/// The way through the stops (and waypoints) on `ways`, the lanes chosen for all stops at once
/// so that the whole trip is shortest.
fn find_on(net: &Network, positions: &[Option<DVec3>], left_hand: bool, ways: Ways, vias: &[(usize, Vec<usize>)], pins: &[Option<StopOn>]) -> Route {
    let mut r = Route { ways: Some(ways), ..Default::default() };
    let mut points: Vec<Point> = Vec::new();
    for (i, p) in positions.iter().enumerate() {
        match p {
            None => r.problems.push(Problem::NoObject(i)),
            Some(p) => {
                let cands = match pins.get(i) {
                    Some(Some(on)) => vec![(*on, 0.0)],
                    _ => candidates(net, *p, left_hand, ways),
                };
                if cands.is_empty() {
                    r.problems.push(Problem::NoRoad(i));
                }
                points.push(Point { stop: i, via: false, at: *p, cands });
            }
        }
        for (_, lanes) in vias.iter().filter(|v| v.0 == i && i + 1 < positions.len()) {
            let cands: Vec<(StopOn, f64)> = lanes.iter().filter(|&&l| net.lanes[l].rail == ways.rail()).map(|&lane| (StopOn { lane, along: 0.0, off: 0.0, right: false }, 0.0)).collect();
            if let Some(c) = cands.first() {
                let lane = &net.lanes[c.0.lane];
                points.push(Point { stop: i, via: true, at: lane.point_at(lane.length() / 2.0), cands });
            }
        }
    }
    if !r.problems.is_empty() || points.is_empty() {
        return r;
    }
    // best[i][c]: how point i is reached on candidate c
    let mut best: Vec<Vec<Option<Best>>> = vec![points[0].cands.iter().map(|c| Some(Best { cost: c.1, prev: 0, leg: 0.0, along: c.0.along })).collect()];
    let mut ways: Vec<HashMap<(usize, usize), Vec<usize>>> = Vec::new();
    for i in 1..points.len() {
        let (before, here) = (&points[i - 1], &points[i]);
        let mut row: Vec<Option<Best>> = vec![None; here.cands.len()];
        let mut leg_ways = HashMap::new();
        let dist = (here.at - before.at).truncate().length();
        let max = dist * 4.0 + 3000.0;
        for (pc, prev) in before.cands.iter().enumerate() {
            let Some(b) = best[i - 1][pc] else { continue };
            let found = search(net, prev.0.lane, b.along, max);
            for (cc, cur) in here.cands.iter().enumerate() {
                let lane = &net.lanes[cur.0.lane];
                let same = cur.0.lane == prev.0.lane;
                // (a waypoint is on the way already where its path is being driven)
                let along = if here.via && same { b.along } else { cur.0.along };
                let leg = if same && along >= b.along {
                    Some((cost(lane, along - b.along), along - b.along, vec![cur.0.lane]))
                } else {
                    found.get(&cur.0.lane).map(|r| (r.cost + cost(lane, along), r.metres + along, way(&found, prev.0.lane, cur.0.lane)))
                };
                let Some((c, leg, w)) = leg else { continue };
                let total = b.cost + c + cur.1;
                if row[cc].map(|x| total < x.cost).unwrap_or(true) {
                    row[cc] = Some(Best { cost: total, prev: pc, leg, along });
                    leg_ways.insert((pc, cc), w);
                }
            }
        }
        if row.iter().all(|x| x.is_none()) {
            r.problems.push(Problem::NoWay(before.stop));
            // (the way as far as it was found, to pick the rest of it by hand from there)
            back(net, &mut r, &points, &best, &ways);
            return r;
        }
        best.push(row);
        ways.push(leg_ways);
    }
    back(net, &mut r, &points, &best, &ways);
    r
}

/// The way through the points found so far (`best` and `ways` as far as they reach), back
/// from the cheapest last of them, put into `r`.
fn back(net: &Network, r: &mut Route, points: &[Point], best: &[Vec<Option<Best>>], ways: &[HashMap<(usize, usize), Vec<usize>>]) {
    // back from the cheapest last point
    let last = best.len() - 1;
    let mut c = (0..best[last].len()).filter(|&c| best[last][c].is_some()).min_by(|&a, &b| best[last][a].unwrap().cost.total_cmp(&best[last][b].unwrap().cost)).unwrap();
    let mut picks = vec![c; points.len()];
    let mut metres = vec![0.0; last];
    for i in (1..=last).rev() {
        let b = best[i][c].unwrap();
        metres[i - 1] = b.leg;
        c = b.prev;
        picks[i - 1] = c;
    }
    let first = points[0].cands[picks[0]].0;
    r.lanes.push(first.lane);
    r.stops.push((0, first));
    let mut leg = 0.0;
    for i in 1..=last {
        let w = &ways[i - 1][&(picks[i - 1], picks[i])];
        // (the leg's way starts on the lane the last one ended on)
        r.lanes.extend(w.iter().skip(1));
        leg += metres[i - 1];
        let from = points[i - 1].stop;
        if w.iter().any(|l| net.lanes[*l].against) && r.against.last() != Some(&from) {
            r.against.push(from);
        }
        if !points[i].via {
            r.stops.push((r.lanes.len() - 1, points[i].cands[picks[i]].0));
            r.legs.push(std::mem::take(&mut leg));
        }
    }
}
