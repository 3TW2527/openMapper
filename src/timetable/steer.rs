//! The piece of a trip's way between two of its stops, found anew: over the waypoints put there,
//! in their order, by the shortest way the lanes allow. Both stops stay on their lanes, a waypoint
//! is driven from end to end, and no path is driven against its direction. Where that leads
//! nowhere, or far round, it is said which path is in the way ([`Why`]).

use std::collections::{BinaryHeap, HashMap, HashSet};

use glam::DVec3;

use super::network::{Lane, Network};
use super::route::{Route, StopOn, LANE_CHANGE};
use super::way;

/// What leaving a stop's lane at its start costs more (m): the bus is not at the stop then.
const OFF_THE_STOP: f64 = 500.0;
/// How far round a piece may lead: so many times the straight line, and more (m).
const ROUND: (f64, f64) = (4.0, 3000.0);
/// What each path driven the wrong way, and each joint that is none, counts when it is looked for
/// what is in the way (m): the way with the fewest of them is the one meant.
const WRONG: f64 = 60.0;
const LOOSE: f64 = 150.0;
/// How far apart two lanes that were meant to join may lie (m).
const NEAR: f64 = 6.0;
/// How much shorter a way must be for what is in the way of it to be worth a word (m).
const WORTH: f64 = 100.0;
/// The least a detour leads round to be listed (m).
const DETOUR: f64 = 30.0;

/// Why the way cannot be led so.
#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// These lanes run the other way.
    WrongWay(Vec<usize>),
    /// The first lane does not join the second (m between them).
    Apart(usize, usize, f64),
    /// The route goes over it already.
    Already,
    NoRoad,
}

impl Why {
    /// The lanes to look at.
    pub fn lanes(&self) -> Vec<usize> {
        match self {
            Why::WrongWay(l) => l.clone(),
            Why::Apart(a, b, _) => vec![*a, *b],
            Why::Already | Why::NoRoad => Vec::new(),
        }
    }
}

/// How a lane's start is reached.
#[derive(Clone, Copy)]
struct Reach {
    cost: f64,
    prev: usize,
    metres: f64,
    /// Over a joint that is none.
    loose: bool,
}

#[derive(PartialEq)]
struct Node(f64, usize);
impl Eq for Node {}
impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Node {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}

/// Where a piece goes on from: a stop on a lane, or a lane driven to its end.
#[derive(Clone, Copy)]
struct Start {
    lane: usize,
    along: f64,
    stop: bool,
}

/// What may be driven.
#[derive(Clone, Copy)]
struct Rules<'a> {
    /// Lanes the trip drove there before: taken where another is just as short.
    old: &'a HashSet<usize>,
    /// Anything, to see what is in the way: lanes against their direction, joints that are none.
    loose: Option<&'a HashMap<(i64, i64), Vec<usize>>>,
}

fn end_of(l: &Lane) -> DVec3 {
    *l.pts.last().unwrap()
}

fn turn(l: &Lane, end: bool) -> glam::DVec2 {
    let n = l.pts.len();
    let (p, q) = if end { (l.pts[n - 2], l.pts[n - 1]) } else { (l.pts[0], l.pts[1]) };
    (q - p).truncate().normalize_or_zero()
}

fn cell(p: DVec3) -> (i64, i64) {
    ((p.x / NEAR).floor() as i64, (p.y / NEAR).floor() as i64)
}

/// The lanes by where they start.
fn starts(net: &Network) -> HashMap<(i64, i64), Vec<usize>> {
    let mut out: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, l) in net.lanes.iter().enumerate() {
        out.entry(cell(l.pts[0])).or_default().push(i);
    }
    out
}

/// The lanes that start near the end of `l`, going on much the same way, but not joined to it.
fn nearly(net: &Network, starts: &HashMap<(i64, i64), Vec<usize>>, l: usize) -> Vec<(usize, f64)> {
    let a = &net.lanes[l];
    let (p, h) = (end_of(a), turn(a, true));
    let c = cell(p);
    let mut out = Vec::new();
    for dx in -1..=1 {
        for dy in -1..=1 {
            for &j in starts.get(&(c.0.saturating_add(dx), c.1.saturating_add(dy))).into_iter().flatten() {
                let b = &net.lanes[j];
                let d = (b.pts[0] - p).length();
                if d <= NEAR && b.key != a.key && b.rail == a.rail && h.dot(turn(b, false)) > 0.3 && !a.next.contains(&j) {
                    out.push((j, d));
                }
            }
        }
    }
    out
}

/// The shortest ways from `s` to the start of every lane within `max` metres (to `target` alone,
/// where one is given: also where that one lies against its direction, a stop being on it).
fn reach(net: &Network, s: Start, target: Option<usize>, max: f64, rules: Rules) -> HashMap<usize, Reach> {
    let mut best: HashMap<usize, Reach> = HashMap::new();
    let mut heap = BinaryHeap::new();
    let mut done: HashSet<usize> = HashSet::new();
    let may = |l: usize| rules.loose.is_some() || !net.lanes[l].against || target == Some(l);
    let like = |l: usize| if rules.old.contains(&l) { 1.0 - 1e-6 } else { 1.0 };
    let wrong = |l: usize| if net.lanes[l].against && target != Some(l) { WRONG } else { 0.0 };
    let offer = |best: &mut HashMap<usize, Reach>, heap: &mut BinaryHeap<Node>, l: usize, r: Reach| {
        if may(l) && best.get(&l).is_none_or(|b| r.cost < b.cost) {
            best.insert(l, r);
            heap.push(Node(r.cost, l));
        }
    };
    let on = |best: &mut HashMap<usize, Reach>, heap: &mut BinaryHeap<Node>, l: usize, cost: f64, metres: f64| {
        for &n in &net.lanes[l].next {
            offer(best, heap, n, Reach { cost: cost + wrong(n), prev: l, metres, loose: false });
        }
        for (n, _) in rules.loose.map(|s| nearly(net, s, l)).unwrap_or_default() {
            offer(best, heap, n, Reach { cost: cost + wrong(n) + LOOSE, prev: l, metres, loose: true });
        }
    };
    let rest = if s.stop { net.lanes[s.lane].length() - s.along } else { 0.0 };
    on(&mut best, &mut heap, s.lane, rest * like(s.lane), rest);
    if s.stop {
        // (across at the stop: the lane beside, as if its start lay `along` back)
        for &n in &net.lanes[s.lane].side {
            offer(&mut best, &mut heap, n, Reach { cost: OFF_THE_STOP, prev: s.lane, metres: -s.along, loose: false });
        }
    }
    while let Some(Node(_, l)) = heap.pop() {
        if !done.insert(l) {
            continue;
        }
        if target == Some(l) {
            break;
        }
        let r = best[&l];
        let len = net.lanes[l].length();
        if r.metres + len > max {
            continue;
        }
        on(&mut best, &mut heap, l, r.cost + len * like(l), r.metres + len);
        for &n in &net.lanes[l].side {
            offer(&mut best, &mut heap, n, Reach { cost: r.cost + LANE_CHANGE * like(l).min(like(n)) + wrong(n), prev: l, metres: r.metres, loose: false });
        }
    }
    best
}

/// The lanes from `a` (left out) to `b` (in) along a [`reach`] from `a`.
fn back(found: &HashMap<usize, Reach>, a: usize, b: usize) -> Vec<usize> {
    let mut out = vec![b];
    let mut at = found[&b].prev;
    // (`a` may be come back to: only the first step starts from it)
    while at != a && out.len() < 100_000 {
        out.push(at);
        at = found[&at].prev;
    }
    out.reverse();
    out
}

fn point(net: &Network, lane: usize, along: f64) -> glam::DVec2 {
    net.lanes[lane].point_at(along).truncate()
}

/// A piece found: its lanes (both stops' in), what it costs and the metres driven.
#[derive(Clone)]
struct Found {
    lanes: Vec<usize>,
    cost: f64,
    metres: f64,
    loose: Vec<(usize, usize)>,
}

/// The cheapest piece from stop `a` to stop `b` over the paths `vias` (the lanes along each, one
/// of them driven), within `max` metres a hop where given.
fn piece(net: &Network, a: &StopOn, b: &StopOn, vias: &[Vec<usize>], max: Option<f64>, rules: Rules) -> Option<Found> {
    let mut at: Vec<(Start, Found)> = vec![(Start { lane: a.lane, along: a.along, stop: true }, Found { lanes: vec![a.lane], cost: 0.0, metres: 0.0, loose: Vec::new() })];
    let hop = |s: &Start, f: &Found, to: usize, along: f64| -> Option<Found> {
        let far = (point(net, to, along) - point(net, s.lane, if s.stop { s.along } else { net.lanes[s.lane].length() })).length();
        let found = reach(net, *s, Some(to), max.unwrap_or(far * ROUND.0 + ROUND.1), rules);
        let r = found.get(&to)?;
        let way = back(&found, s.lane, to);
        let mut loose = f.loose.clone();
        loose.extend(way.iter().filter(|l| found[l].loose).map(|l| (found[l].prev, *l)));
        let mut lanes = f.lanes.clone();
        lanes.extend(way);
        Some(Found { lanes, cost: f.cost + r.cost, metres: f.metres + r.metres, loose })
    };
    for v in vias {
        let mut next: Vec<(Start, Found)> = Vec::new();
        for &l in v.iter().filter(|&&l| rules.loose.is_some() || !net.lanes[l].against) {
            let whole = net.lanes[l].length();
            let best = at
                .iter()
                .filter_map(|(s, f)| {
                    if s.lane == l {
                        // (it is being driven already)
                        return Some((*s, f.clone()));
                    }
                    let f = hop(s, f, l, whole / 2.0)?;
                    let cost = f.cost + whole + if net.lanes[l].against { WRONG } else { 0.0 };
                    Some((Start { lane: l, along: 0.0, stop: false }, Found { cost, metres: f.metres + whole, ..f }))
                })
                .min_by(|x, y| x.1.cost.total_cmp(&y.1.cost));
            next.extend(best);
        }
        at = next;
    }
    at.iter()
        .filter_map(|(s, f)| {
            if s.lane == b.lane {
                let rest = if s.stop { b.along - s.along } else { b.along - net.lanes[s.lane].length() };
                if !s.stop || rest >= 0.0 {
                    return Some(Found { cost: f.cost + rest, metres: f.metres + rest, ..f.clone() });
                }
            }
            let f = hop(s, f, b.lane, b.along)?;
            Some(Found { cost: f.cost + b.along, metres: f.metres + b.along, ..f })
        })
        .min_by(|x, y| x.cost.total_cmp(&y.cost))
}

/// What the way `f`, found with everything allowed, has that is not.
fn in_the_way(net: &Network, f: &Found, a: usize, b: usize) -> Option<Why> {
    let wrong: Vec<usize> = f.lanes.iter().copied().filter(|&l| net.lanes[l].against && l != a && l != b).collect();
    match (f.loose.first(), wrong.is_empty()) {
        (_, false) => Some(Why::WrongWay(wrong)),
        (Some(&(x, y)), _) => Some(Why::Apart(x, y, (net.lanes[y].pts[0] - end_of(&net.lanes[x])).length())),
        _ => None,
    }
}

/// The lanes from stop `a` to stop `b` over the paths `vias`, in order: the shortest way allowed.
/// `old`: what was driven there before, taken where it is as short.
pub fn stretch(net: &Network, a: &StopOn, b: &StopOn, vias: &[Vec<usize>], old: &[usize]) -> Result<Vec<usize>, Why> {
    let old: HashSet<usize> = old.iter().copied().collect();
    if let Some(f) = piece(net, a, b, vias, None, Rules { old: &old, loose: None }) {
        return Ok(f.lanes);
    }
    let starts = starts(net);
    Err(piece(net, a, b, vias, None, Rules { old: &old, loose: Some(&starts) }).and_then(|f| in_the_way(net, &f, a.lane, b.lane)).unwrap_or(Why::NoRoad))
}

/// What keeps a shorter way than `now` metres from stop `a` to stop `b` from being driven, and how
/// much shorter it would be.
pub fn hindrance(net: &Network, a: &StopOn, b: &StopOn, vias: &[Vec<usize>], now: f64) -> Option<(Why, f64)> {
    if now < WORTH {
        return None;
    }
    let (starts, none) = (starts(net), HashSet::new());
    let f = piece(net, a, b, vias, Some(now), Rules { old: &none, loose: Some(&starts) }).filter(|f| f.cost + WORTH < now)?;
    Some((in_the_way(net, &f, a.lane, b.lane)?, now - f.metres))
}

/// Where a waypoint belongs: after which stop, and its place among the waypoints there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub after: usize,
    pub nth: usize,
}

/// The lanes of `r` driven from stop `i` to the next (one left at its start for the lane beside it
/// is not).
fn driven(net: &Network, r: &Route, i: usize) -> HashSet<usize> {
    let l = &r.lanes[r.stops[i].0..=r.stops[i + 1].0];
    (0..l.len()).filter(|&k| k + 1 == l.len() || !way::beside(net, l[k], l[k + 1])).map(|k| l[k]).collect()
}

/// Between which two stops of the way `r` a path clicked (`path`: its lanes) is the least way
/// round, and where among the waypoints there (`vias`: after which stop, and their lanes).
pub fn place(net: &Network, r: &Route, vias: &[(usize, Vec<usize>)], path: &[usize]) -> Result<Place, Why> {
    let n = r.stops.len();
    let Some(&first) = path.first().filter(|_| n >= 2 && r.ok()) else { return Err(Why::NoRoad) };
    let none = HashSet::new();
    let rules = Rules { old: &none, loose: None };
    let mid = point(net, first, net.lanes[first].length() / 2.0);
    let on: Vec<bool> = (0..n - 1).map(|i| driven(net, r, i).iter().any(|l| path.contains(l))).collect();
    let legs: Vec<usize> = (0..n - 1).filter(|&i| !on[i]).collect();
    let stop = |i: usize| (&r.stops[i].1, point(net, r.stops[i].1.lane, r.stops[i].1.along));
    // (in a straight line over it: what is far round even so is not looked at)
    let line = |i: usize| (stop(i).1 - mid).length() + (stop(i + 1).1 - mid).length();
    // (the way on from it, once for all)
    let far = legs.iter().map(|&i| line(i)).fold(0.0, f64::max);
    let from: Vec<(usize, HashMap<usize, Reach>)> = path.iter().filter(|&&l| !net.lanes[l].against).map(|&l| (l, reach(net, Start { lane: l, along: 0.0, stop: false }, None, far.min(6000.0) * 2.0 + ROUND.1, rules))).collect();
    let mut order: Vec<(f64, usize)> = legs.iter().map(|&i| (line(i) - way::metres(net, &r.lanes[r.stops[i].0..=r.stops[i + 1].0], stop(i).0.along, stop(i + 1).0.along).min((stop(i).1 - stop(i + 1).1).length() * 2.0), i)).collect();
    order.sort_by(|x, y| x.0.total_cmp(&y.0));
    // (metres round more than without it, metres more than now, where)
    let mut best: Option<(f64, f64, Place)> = None;
    for &(_, i) in &order {
        let (a, b) = (stop(i).0, stop(i + 1).0);
        let there: Vec<Vec<usize>> = vias.iter().filter(|v| v.0 == i).map(|v| v.1.clone()).collect();
        let now = way::metres(net, &r.lanes[r.stops[i].0..=r.stops[i + 1].0], a.along, b.along);
        let straight = (stop(i).1 - stop(i + 1).1).length();
        // (not even in a straight line less round than the best so far)
        if best.as_ref().is_some_and(|x| line(i) - now.max(straight) > x.0 + 1.0) {
            continue;
        }
        // (does the road on from it lead to the next stop at all?)
        if there.is_empty() && !from.iter().any(|(l, f)| *l == b.lane || f.contains_key(&b.lane)) {
            continue;
        }
        let without = piece(net, a, b, &there, Some(now.max(1.0) + 1.0), rules).map(|f| f.cost).unwrap_or(now);
        for nth in 0..=there.len() {
            let mut v = there.clone();
            v.insert(nth, path.to_vec());
            let Some(f) = piece(net, a, b, &v, None, rules) else { continue };
            let (round, more) = (f.cost - without, f.metres - now);
            let better = match &best {
                None => true,
                Some(x) if (round - x.0).abs() <= 1.0 => more < x.1 - 1.0,
                Some(x) => round < x.0,
            };
            if better {
                best = Some((round, more, Place { after: i, nth }));
            }
        }
    }
    // (on the route already elsewhere: only where it is the straight way of another stretch)
    if on.contains(&true) && best.as_ref().is_none_or(|b| b.0 > 1.0 || b.1 > -1.0) {
        return Err(Why::Already);
    }
    if let Some(b) = best {
        return Ok(b.2);
    }
    // what is in the way, on the stretches it lies nearest to
    let starts = starts(net);
    let mut why: Option<(f64, Why)> = None;
    for &(_, i) in order.iter().take(3) {
        let (a, b) = (stop(i).0, stop(i + 1).0);
        let now = way::metres(net, &r.lanes[r.stops[i].0..=r.stops[i + 1].0], a.along, b.along);
        let Some(f) = piece(net, a, b, &[path.to_vec()], None, Rules { old: &none, loose: Some(&starts) }) else { continue };
        if why.as_ref().is_none_or(|w| f.cost - now < w.0) {
            if let Some(w) = in_the_way(net, &f, a.lane, b.lane) {
                why = Some((f.cost - now, w));
            }
        }
    }
    Err(why.map(|w| w.1).unwrap_or(Why::NoRoad))
}

/// The way `r` with the piece from stop `i` to the next in place of the one it has.
pub fn with_piece(net: &Network, r: &Route, i: usize, piece: &[usize]) -> Route {
    let (a, b) = (r.stops[i], r.stops[i + 1]);
    let mut out = r.clone();
    out.lanes.splice(a.0..=b.0, piece.iter().copied());
    for s in out.stops.iter_mut().skip(i + 1) {
        s.0 = s.0 + piece.len() - (b.0 - a.0 + 1);
    }
    if let Some(l) = out.legs.get_mut(i) {
        *l = way::metres(net, piece, a.1.along, b.1.along);
    }
    out.against.retain(|k| *k != i);
    if piece.iter().any(|l| net.lanes[*l].against) {
        out.against.push(i);
        out.against.sort();
    }
    out
}

/// The way `r` led over waypoints (`vias`: after which stop, and the lanes of each; none: that
/// piece the shortest way). Err: after which stop it cannot be, and why.
pub fn led(net: &Network, r: &Route, vias: &[(usize, Vec<usize>)]) -> Result<Route, (usize, Why)> {
    if !r.ok() || r.stops.len() < 2 {
        return Ok(r.clone());
    }
    let mut out = r.clone();
    for i in 0..r.stops.len() - 1 {
        if !vias.iter().any(|v| v.0 == i) {
            continue;
        }
        let there: Vec<Vec<usize>> = vias.iter().filter(|v| v.0 == i && !v.1.is_empty()).map(|v| v.1.clone()).collect();
        let ((ka, a), (kb, b)) = (r.stops[i], r.stops[i + 1]);
        let lanes = stretch(net, &a, &b, &there, &r.lanes[ka..=kb]).map_err(|w| (i, w))?;
        out = with_piece(net, &out, i, &lanes);
    }
    Ok(out)
}

/// A stretch that is longer than the lanes would have it.
#[derive(Debug, Clone, PartialEq)]
pub struct Detour {
    pub trip: String,
    /// The stop it starts at: its place in the trip.
    pub after: usize,
    pub from: i64,
    pub to: i64,
    pub now: f64,
    pub could: f64,
}

/// The detours of the trip `trip` that drives `r` through `stations`; `known`: pieces worked out
/// before (by both stops' places), for the trips that share them.
pub fn detours(net: &Network, trip: &str, r: &Route, stations: &[i64], known: &mut HashMap<[u64; 4], Option<f64>>) -> Vec<Detour> {
    let none = HashSet::new();
    let mut out = Vec::new();
    if !r.ok() || r.stops.len() != stations.len() {
        return out;
    }
    for i in 0..r.stops.len() - 1 {
        let ((ka, a), (kb, b)) = (r.stops[i], r.stops[i + 1]);
        let now = way::metres(net, &r.lanes[ka..=kb], a.along, b.along);
        if now < DETOUR {
            continue;
        }
        let key = [a.lane as u64, a.along.to_bits(), b.lane as u64, b.along.to_bits()];
        let could = *known.entry(key).or_insert_with(|| piece(net, &a, &b, &[], Some(now), Rules { old: &none, loose: None }).map(|f| f.metres));
        if let Some(could) = could.filter(|c| now - c >= DETOUR) {
            out.push(Detour { trip: trip.to_string(), after: i, from: stations[i], to: stations[i + 1], now, could });
        }
    }
    out
}
