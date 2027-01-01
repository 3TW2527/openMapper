//! A trip's way as a list of the map's paths, picked by hand as in OMSI 2's editor: the
//! paths a saved track names, where two of them do not join (a gap the game's bus loses its
//! way at), a path clicked put into the way (the paths to it filled in), and the stops found
//! along it.

use std::collections::{BinaryHeap, HashMap, HashSet};

use glam::DVec3;
use omsi_timetable::TrackEntry;

use super::network::{Network, PathKey};
use super::route::{Problem, Route, StopOn, Ways, LANE_CHANGE};
use crate::doc::TileKey;

/// How far from a stop a path of the way may run to serve it (m).
const REACH: f64 = 15.0;

/// How far a way is filled in from a path to one clicked (m).
const FILL: f64 = 3000.0;

/// How far lane `b` starts from where lane `a` ends, where it does not run on from it (m);
/// 0 where it does, or is the lane beside it (a lane change, as OMSI 2's station links make
/// them too). The network links lanes as the game joins paths (see `network`), so a path
/// that is not linked to the one before is where the game's bus loses its way.
pub fn gap(net: &Network, a: usize, b: usize) -> f64 {
    let (la, lb) = (&net.lanes[a], &net.lanes[b]);
    if la.next.contains(&b) || beside(net, a, b) {
        return 0.0;
    }
    let d = lb.pts[0] - *la.pts.last().unwrap();
    // (a path that starts right where the last one ends goes on from it, also where the network
    // leads over a short piece laid along the two instead)
    if a != b && d.length() <= TOUCH && heading(la, true).dot(heading(lb, false)) > 0.5 {
        return 0.0;
    }
    d.length().max(0.01)
}

/// How near the end of a path and the start of the next touch (m).
const TOUCH: f64 = 0.3;

/// How far apart two lanes of a junction may lie for a way to change between them (m).
const ACROSS: f64 = 12.0;

/// The way a lane runs at its end, or at its start.
fn heading(l: &super::network::Lane, end: bool) -> glam::DVec2 {
    let n = l.pts.len();
    let (p, q) = if end { (l.pts[n - 2], l.pts[n - 1]) } else { (l.pts[0], l.pts[1]) };
    (q - p).truncate().normalize_or_zero()
}

/// The way goes over from lane `a` to `b` beside it where both begin (`a` is not driven): one of
/// the same road, or of the same junction going the same way.
pub fn beside(net: &Network, a: usize, b: usize) -> bool {
    let (la, lb) = (&net.lanes[a], &net.lanes[b]);
    if la.next.contains(&b) {
        return false;
    }
    if la.side.contains(&b) {
        return true;
    }
    if a == b || la.rail || lb.rail || la.against != lb.against || (la.key.tile, la.key.id) != (lb.key.tile, lb.key.id) {
        return false;
    }
    let (h, d) = (heading(la, false), (lb.pts[0] - la.pts[0]).truncate());
    h.dot(heading(lb, false)) > 0.9 && h.dot(d).abs() < 3.0 && d.length() <= ACROSS
}

/// The metres driven along `lanes`, from `from` along the first to `to` along the last.
pub fn metres(net: &Network, lanes: &[usize], from: f64, to: f64) -> f64 {
    let driven: f64 = lanes.windows(2).filter(|w| !beside(net, w[0], w[1])).map(|w| net.lanes[w[0]].length()).sum();
    (driven + to - from).max(0.0)
}

/// The places along `lanes` where a path does not join the next: (index of the path before
/// it, metres between them).
pub fn gaps(net: &Network, lanes: &[usize]) -> Vec<(usize, f64)> {
    lanes.windows(2).enumerate().map(|(i, w)| (i, gap(net, w[0], w[1]))).filter(|(_, d)| *d > 0.0).collect()
}

/// The lanes a saved track names, as the network holds them (None: a path the network does
/// not have). Each path is taken the way that joins its neighbours best (a two-way path has
/// a lane each way).
pub fn lanes_of_track(net: &Network, entries: &[TrackEntry], order: &[TileKey]) -> Vec<Option<usize>> {
    let options: Vec<Vec<usize>> = entries
        .iter()
        .map(|e| match e.values[..] {
            [id, path, tile, ..] => order.get(tile as usize).and_then(|t| net.by_key.get(&PathKey { tile: *t, id: id as i64, path: path as usize })).cloned().unwrap_or_default(),
            _ => Vec::new(),
        })
        .collect();
    // (the cheapest choice through the whole list: the gaps, a lane against its path's
    // direction a little more)
    let own = |l: usize| if net.lanes[l].against { 1.0 } else { 0.0 };
    let mut best: Vec<Vec<(f64, usize)>> = Vec::with_capacity(options.len());
    for (i, o) in options.iter().enumerate() {
        let row: Vec<(f64, usize)> = o
            .iter()
            .map(|&l| {
                let prev = if i > 0 { options[i - 1].iter().enumerate().map(|(k, &p)| (best[i - 1][k].0 + gap(net, p, l).min(50.0), k)).min_by(|a, b| a.0.total_cmp(&b.0)) } else { None };
                let (c, k) = prev.unwrap_or((0.0, usize::MAX));
                (c + own(l), k)
            })
            .collect();
        best.push(row);
    }
    let mut out = vec![None; options.len()];
    let mut pick: Option<usize> = None;
    for i in (0..options.len()).rev() {
        let k = match pick {
            Some(k) if k != usize::MAX => k,
            _ => match (0..options[i].len()).min_by(|&a, &b| best[i][a].0.total_cmp(&best[i][b].0)) {
                Some(k) => k,
                None => {
                    pick = None;
                    continue;
                }
            },
        };
        out[i] = Some(options[i][k]);
        pick = Some(best[i][k].1);
    }
    out
}

/// The way along `lanes` through the stops at `positions`: each stop where the way passes
/// it, after the one before. The way may run on before the first stop and after the last.
pub fn along(net: &Network, lanes: &[usize], positions: &[Option<DVec3>], left_hand: bool) -> Route {
    let ways = lanes.first().map(|l| if net.lanes[*l].rail { Ways::Rail } else { Ways::Road });
    let mut r = Route { lanes: lanes.to_vec(), ways, by_hand: true, ..Default::default() };
    let mut from = (0usize, f64::MIN);
    let mut found: Vec<Option<(usize, StopOn)>> = Vec::new();
    for (i, p) in positions.iter().enumerate() {
        let Some(p) = p else {
            r.problems.push(Problem::NoObject(i));
            found.push(None);
            continue;
        };
        // the first lanes from where the last stop was that pass it, the nearest of them
        let mut pick: Option<(usize, StopOn, f64)> = None;
        for k in from.0..lanes.len() {
            let lane = &net.lanes[lanes[k]];
            let (a, off, right) = lane.project(p.truncate());
            let ok = off <= REACH && (k > from.0 || a >= from.1);
            if !ok {
                if pick.is_some() {
                    break;
                }
                continue;
            }
            let score = off + if right != left_hand { 0.0 } else { 25.0 };
            if pick.as_ref().map(|x| score < x.2).unwrap_or(true) {
                pick = Some((k, StopOn { lane: lanes[k], along: a, off, right }, score));
            }
        }
        match pick {
            Some((k, s, _)) => {
                from = (k, s.along);
                found.push(Some((k, s)));
            }
            None => {
                r.problems.push(Problem::OffWay(i));
                found.push(None);
            }
        }
    }
    if found.iter().any(|f| f.is_none()) {
        return r;
    }
    r.stops = found.into_iter().flatten().collect();
    for w in r.stops.windows(2) {
        let ((a, sa), (b, sb)) = (w[0], w[1]);
        r.legs.push(metres(net, &lanes[a..=b], sa.along, sb.along));
    }
    for (k, w) in r.stops.windows(2).enumerate() {
        if lanes[w[0].0..=w[1].0].iter().any(|l| net.lanes[*l].against) {
            r.against.push(k);
        }
    }
    r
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
        o.0.total_cmp(&self.0)
    }
}

/// What driving a lane costs the filling in (m; against its path's direction far more).
fn cost(net: &Network, l: usize) -> f64 {
    let lane = &net.lanes[l];
    if lane.against {
        lane.length() * 4.0 + 150.0
    } else {
        lane.length()
    }
}

/// The lanes reached from the end of lane `a` within [`FILL`]: (cost to their start, the
/// lane before), on along the lanes or across to the lane beside.
fn search_from(net: &Network, a: usize) -> HashMap<usize, (f64, usize)> {
    search_by(net, a, |l| cost(net, l))
}

/// [`search_from`] with a cost of its own for each lane.
fn search_by(net: &Network, a: usize, cost: impl Fn(usize) -> f64) -> HashMap<usize, (f64, usize)> {
    let mut best: HashMap<usize, (f64, usize)> = HashMap::new();
    let mut heap = BinaryHeap::new();
    let mut done = HashSet::new();
    for &n in net.lanes[a].next.iter().chain(&net.lanes[a].side) {
        best.insert(n, (0.0, a));
        heap.push(Node(0.0, n));
    }
    while let Some(Node(c, l)) = heap.pop() {
        if !done.insert(l) || c > FILL {
            continue;
        }
        let lane = &net.lanes[l];
        let steps = lane.next.iter().map(|&n| (n, c + cost(l))).chain(lane.side.iter().map(|&n| (n, c + LANE_CHANGE)));
        for (n, cn) in steps {
            if best.get(&n).map(|x| cn < x.0).unwrap_or(true) {
                best.insert(n, (cn, l));
                heap.push(Node(cn, n));
            }
        }
    }
    best
}

/// The lanes from whose end lane `b` is reached within [`FILL`]: (cost from their end to
/// `b`'s start, the lane after).
fn search_to(net: &Network, b: usize) -> HashMap<usize, (f64, usize)> {
    let mut prev: HashMap<usize, Vec<(usize, bool)>> = HashMap::new();
    for (i, l) in net.lanes.iter().enumerate() {
        for &n in &l.next {
            prev.entry(n).or_default().push((i, false));
        }
        for &n in &l.side {
            prev.entry(n).or_default().push((i, true));
        }
    }
    let mut best: HashMap<usize, (f64, usize)> = HashMap::new();
    let mut heap = BinaryHeap::new();
    let mut done = HashSet::new();
    for &(p, _) in prev.get(&b).map(|v| v.as_slice()).unwrap_or(&[]) {
        best.insert(p, (0.0, b));
        heap.push(Node(0.0, p));
    }
    while let Some(Node(c, l)) = heap.pop() {
        if !done.insert(l) || c > FILL {
            continue;
        }
        for &(p, side) in prev.get(&l).map(|v| v.as_slice()).unwrap_or(&[]) {
            let cp = c + if side { LANE_CHANGE } else { cost(net, l) };
            if best.get(&p).map(|x| cp < x.0).unwrap_or(true) {
                best.insert(p, (cp, l));
                heap.push(Node(cp, p));
            }
        }
    }
    best
}

/// The lanes between `a` and `b` along a [`search_from`] of `a`.
fn path_from(found: &HashMap<usize, (f64, usize)>, a: usize, b: usize) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    let mut at = found.get(&b)?.1;
    while at != a {
        out.push(at);
        at = found.get(&at)?.1;
        if out.len() > 100_000 {
            return None;
        }
    }
    out.reverse();
    Some(out)
}

/// The lanes between `a` and `b` along a [`search_to`] of `b`.
fn path_to(found: &HashMap<usize, (f64, usize)>, a: usize, b: usize) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    let mut at = found.get(&a)?.1;
    while at != b {
        out.push(at);
        at = found.get(&at)?.1;
        if out.len() > 100_000 {
            return None;
        }
    }
    Some(out)
}

/// The way with lane `l` (a path clicked) in it, the lanes to it filled in: in place of the
/// lanes it is a way round (another branch at a junction, or a path that mends a gap), else
/// after the end or before the start, whichever adds the least driving. A lane of the way
/// clicked is taken out (at the ends the way is shorter; in between it leaves a gap to mend).
pub fn with_lane(net: &Network, lanes: &[usize], l: usize) -> Vec<usize> {
    if let Some(i) = lanes.iter().position(|x| *x == l) {
        let mut out = lanes.to_vec();
        out.remove(i);
        return out;
    }
    let Some(&last) = lanes.last() else { return vec![l] };
    let from_l = search_from(net, l);
    let to_l = search_to(net, l);
    let len_l = net.lanes[l].length();
    // (what each choice adds to the way, in metres driven)
    let mut best: Option<(f64, Vec<usize>)> = None;
    let mut offer = |extra: f64, way: Option<Vec<usize>>| {
        if let Some(w) = way {
            if best.as_ref().map(|b| extra < b.0).unwrap_or(true) {
                best = Some((extra, w));
            }
        }
    };
    // after the end
    if let Some(c) = to_l.get(&last) {
        offer(c.0 + len_l, path_to(&to_l, last, l).map(|w| {
            let mut out = lanes.to_vec();
            out.extend(w);
            out.push(l);
            out
        }));
    }
    // before the start
    if let Some(c) = from_l.get(&lanes[0]) {
        offer(c.0 + len_l, path_from(&from_l, l, lanes[0]).map(|w| {
            let mut out = vec![l];
            out.extend(w);
            out.extend_from_slice(lanes);
            out
        }));
    }
    // a way round: from a lane of the way to `l` and on to a later one, in place of the lanes
    // between. Something must be left out, or a gap mended: a way from one lane to the next
    // that joins it already is only a loop (round the block, or back to the start of the
    // line from a path clicked past its end).
    let mut left_out = vec![0.0; lanes.len() + 1];
    for (k, x) in lanes.iter().enumerate() {
        left_out[k + 1] = left_out[k] + net.lanes[*x].length();
    }
    for i in 0..lanes.len() {
        let Some(&(ci, _)) = to_l.get(&lanes[i]) else { continue };
        for j in i + 1..lanes.len() {
            let Some(&(cj, _)) = from_l.get(&lanes[j]) else { continue };
            if j == i + 1 && gap(net, lanes[i], lanes[j]) == 0.0 {
                continue;
            }
            let out = left_out[j] - left_out[i + 1];
            let detour = ci + len_l + cj;
            // (not a way round far longer, or far shorter, than what it takes the place of)
            if detour > out * 2.0 + 300.0 || out > detour * 2.0 + 300.0 {
                continue;
            }
            offer(detour - out, path_to(&to_l, lanes[i], l).zip(path_from(&from_l, l, lanes[j])).map(|(before, after)| {
                let mut w = lanes[..=i].to_vec();
                w.extend(before);
                w.push(l);
                w.extend(after);
                w.extend_from_slice(&lanes[j..]);
                w
            }));
        }
    }
    if let Some((_, w)) = best {
        return w;
    }
    // nowhere joined: at the end, a gap before it
    let mut out = lanes.to_vec();
    out.push(l);
    out
}

/// What an edit made after a path of the way comes to (see [`go_on`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Edited {
    pub lanes: Vec<usize>,
    /// Where the path clicked stands in it: the next edit goes on from there.
    pub at: usize,
}

/// How much shorter another way on must be for it to take the place of the old one (m).
const SHORTER: f64 = 30.0;

/// The way led over lane `l` (a path clicked) after its lane number `at`: up to `at` nothing
/// changes, the lanes to `l` are filled in (along the way as it was where that leads there), and
/// from `l` the bus goes back to the old way. It keeps to the lane clicked while that runs beside
/// the old way. Where the road on from `l` is much shorter than the old way up to lane number
/// `until` (the next stop's), the old way was a detour and is left out, unless `keep`.
pub fn go_on(net: &Network, lanes: &[usize], at: usize, l: usize, until: Option<usize>, keep: bool) -> Edited {
    let Some(&a) = lanes.get(at) else { return Edited { lanes: vec![l], at: 0 } };
    let mut out = lanes[..=at].to_vec();
    let after = |x: usize, from: usize| (from..lanes.len()).find(|&k| lanes[k] == x);
    let on_way: HashSet<usize> = lanes[at + 1..].iter().copied().collect();
    let mid = if gap(net, a, l) == 0.0 { Some(Vec::new()) } else { path_from(&search_by(net, a, |x| cost(net, x) * if on_way.contains(&x) { 0.25 } else { 1.0 }), a, l) };
    // (how far the old way is driven before it is left)
    let mut from = at + 1;
    for &x in mid.iter().flatten() {
        if let Some(k) = after(x, from) {
            from = k + 1;
        }
    }
    out.extend(mid.into_iter().flatten());
    out.push(l);
    let here = out.len() - 1;
    let done = |mut out: Vec<usize>, on: Vec<usize>, j: usize| {
        out.extend(on);
        out.extend_from_slice(&lanes[j..]);
        Edited { lanes: out, at: here }
    };
    if from >= lanes.len() {
        return Edited { lanes: out, at: here };
    }
    // (the way to `l` has passed the next stop already: nothing after that is left out, the bus
    // goes back at once)
    let keep = keep || until.is_some_and(|u| u < from);
    let until = until.filter(|u| *u >= from).unwrap_or(lanes.len() - 1).min(lanes.len() - 1);
    let mut left = vec![0.0; lanes.len() + 1];
    for k in (0..lanes.len()).rev() {
        // (a lane left again at its start is not driven)
        left[k] = left[k + 1] + if k + 1 < lanes.len() && beside(net, lanes[k], lanes[k + 1]) { 0.0 } else { net.lanes[lanes[k]].length() };
    }
    let back = search_from(net, l);
    let reach = |j: usize| back.get(&lanes[j]).map(|x| x.0);
    // the shortest way on, and the soonest back on the old way
    let shortest = (from..=until).filter_map(|j| reach(j).map(|c| (c + left[j], j))).min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
    let soonest = (from..lanes.len()).filter_map(|j| reach(j).map(|c| (c + left[from] - left[j], c + left[j], j))).min_by(|x, y| x.0.total_cmp(&y.0).then(x.2.cmp(&y.2)));
    let Some((_, old, soon)) = soonest else {
        // (no way back within reach: what follows stays, a gap before it)
        return done(out, Vec::new(), from);
    };
    if let Some((c, j)) = shortest.filter(|s| !keep && s.0 + SHORTER < old) {
        let _ = c;
        return done(out, path_from(&back, l, lanes[j]).unwrap_or_default(), j);
    }
    // beside the old way: on in the lane clicked, until it ends or the next stop comes
    let road = |x: usize| (net.lanes[x].key.tile, net.lanes[x].key.id);
    let start = [at].into_iter().chain(at + 1..=until).find(|&k| net.lanes[l].spline && road(lanes[k]) == road(l));
    if let Some(mut j) = start {
        while j <= until && road(lanes[j]) == road(l) {
            j += 1;
        }
        let (mut on, mut now, mut best) = (Vec::new(), l, None);
        while j <= until {
            let lane = &net.lanes[now];
            if lane.next.contains(&lanes[j]) {
                best = Some((on.clone(), j));
                break;
            }
            let Some(&n) = lane.next.iter().find(|&&n| road(n) == road(lanes[j]) && !net.lanes[n].against) else { break };
            on.push(n);
            now = n;
            // (the old way may change lanes on this road itself)
            let last = (j..=until).take_while(|&k| road(lanes[k]) == road(n)).last().unwrap_or(j);
            if let Some(k) = (j..=last).rev().find(|&k| lanes[k] == n) {
                on.pop();
                best = Some((on.clone(), k));
                break;
            }
            if net.lanes[n].side.contains(&lanes[last]) && (last < until || best.is_none()) {
                best = Some((on.clone(), last));
            }
            j = last + 1;
        }
        if let Some((on, j)) = best {
            return done(out, on, j);
        }
    }
    done(out, path_from(&back, l, lanes[soon]).unwrap_or_default(), soon)
}

/// The way of paths alone, without stops to lead it between (see [`super::steer`] for one with),
/// led over lane `l` (a path clicked), where in it worked out here: the place that changes the
/// least of it. What follows is as with [`go_on`]; past either end the way is led on to `l`. None:
/// no road leads from the way to it.
pub fn over(net: &Network, lanes: &[usize], l: usize, stops: &[usize]) -> Option<Edited> {
    let Some(&last) = lanes.last() else { return Some(Edited { lanes: vec![l], at: 0 }) };
    let (from_l, to_l) = (search_from(net, l), search_to(net, l));
    let len = net.lanes[l].length();
    let next_stop = |i: usize| stops.iter().copied().filter(|s| *s > i).min();
    let mut left_out = vec![0.0; lanes.len() + 1];
    for (k, x) in lanes.iter().enumerate() {
        left_out[k + 1] = left_out[k] + net.lanes[*x].length();
    }
    // (metres new and metres left out, after which lane; the later one of two alike)
    let mut best: Option<(f64, usize)> = None;
    let mut offer = |score: f64, i: usize| {
        if best.is_none_or(|b| score <= b.0) {
            best = Some((score, i));
        }
    };
    for (i, x) in lanes.iter().enumerate() {
        let Some(&(ci, _)) = to_l.get(x) else { continue };
        // (a bus that leaves this lane at its start does not call at the stop on it)
        if stops.contains(&i) && beside(net, *x, l) {
            continue;
        }
        for j in i + 1..=next_stop(i).unwrap_or(lanes.len() - 1) {
            if let Some(&(cj, _)) = from_l.get(&lanes[j]) {
                offer(ci + len + cj + left_out[j] - left_out[i + 1], i);
            }
        }
    }
    if let Some(&(c, _)) = to_l.get(&last) {
        offer(c + len, lanes.len() - 1);
    }
    let start = from_l.get(&lanes[0]).map(|c| c.0 + len);
    if let Some(s) = start.filter(|s| best.is_none_or(|b| *s < b.0)) {
        let _ = s;
        return Some(begin_at(net, lanes, l));
    }
    let (_, i) = best?;
    Some(go_on(net, lanes, i, l, next_stop(i), false))
}

/// The gap after lane number `k` of the way filled with the shortest way across (None: no road
/// leads there).
pub fn join(net: &Network, lanes: &[usize], k: usize) -> Option<Vec<usize>> {
    let (&a, &b) = (lanes.get(k)?, lanes.get(k + 1)?);
    let mut out = lanes[..=k].to_vec();
    out.extend(path_from(&search_from(net, a), a, b)?);
    out.extend_from_slice(&lanes[k + 1..]);
    Some(out)
}

/// The way begun at lane `l` (a path clicked), the lanes from it to the old start filled in.
pub fn begin_at(net: &Network, lanes: &[usize], l: usize) -> Edited {
    let mut out = vec![l];
    if let Some(&first) = lanes.first() {
        out.extend(path_from(&search_from(net, l), l, first).unwrap_or_default());
        out.extend_from_slice(lanes);
    }
    Edited { lanes: out, at: 0 }
}

/// The lanes of the trip's kind of way under the cursor, seen along the ray from `o` towards
/// `d`, the one meant first: the lane whose middle is nearest the ray itself, so a lane on a
/// bridge is hit where it is seen. Those a deck above hides are left out; of a two-way path's two
/// directions the one traffic takes comes first.
pub fn lanes_under(net: &Network, (o, d): (DVec3, DVec3), reach: f64, ways: Ways) -> Vec<usize> {
    let d = d.normalize_or_zero();
    // (lane, how far from the ray, height there)
    let mut hit: Vec<(usize, f64, f64)> = Vec::new();
    for (i, l) in net.lanes.iter().enumerate() {
        if l.rail != (ways == Ways::Rail) {
            continue;
        }
        // (no point of a path is further from the middle of its ends than half its length)
        let (a, b) = (l.pts[0], *l.pts.last().unwrap());
        let m = (a + b) * 0.5 - o;
        if (m - d * m.dot(d).max(0.0)).length() > l.length() * 0.5 + reach + 1.0 {
            continue;
        }
        let near = l.pts.windows(2).map(|w| ray_to_segment(o, d, w[0], w[1])).min_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((off, z)) = near.filter(|n| n.0 <= reach) {
            hit.push((i, off, z));
        }
    }
    let shown: Vec<(usize, f64, f64)> = hit.iter().filter(|h| !hit.iter().any(|x| x.1 <= 2.0 && x.2 > h.2 + 3.0)).copied().collect();
    let score = |h: &(usize, f64, f64)| h.1 + if net.lanes[h.0].against { 0.4 } else { 0.0 };
    let mut out = shown;
    out.sort_by(|x, y| score(x).total_cmp(&score(y)).then(x.0.cmp(&y.0)));
    let best = out.first().map(|h| h.1).unwrap_or(0.0);
    // (the others there: branches that start together, lanes one on the other)
    out.retain(|h| h.1 <= best + 1.0);
    out.into_iter().map(|h| h.0).collect()
}

/// How near the ray from `o` towards `d` (of length 1) comes to the piece from `a` to `b`, and
/// the height of the piece there.
fn ray_to_segment(o: DVec3, d: DVec3, a: DVec3, b: DVec3) -> (f64, f64) {
    let (e, w) = (b - a, a - o);
    let (ee, de) = (e.length_squared(), d.dot(e));
    let den = ee - de * de;
    let s = if den > 1e-9 { ((de * w.dot(d) - w.dot(e)) / den).clamp(0.0, 1.0) } else { 0.0 };
    let q = a + e * s;
    let t = (q - o).dot(d).max(0.0);
    ((q - o - d * t).length(), q.z)
}

/// The way of trip `name` through its stops at `positions`: over its waypoints where it has some
/// (from what it was before them, see [`super::via`]), its paths picked by hand where
/// they are, else along the track it was read with, else as found along the roads.
pub fn of_trip(net: &Network, tt: &super::Timetable, name: &str, order: &[TileKey], positions: &[Option<DVec3>], left_hand: bool) -> Route {
    if let Some(r) = super::via::way(net, tt, name, order, positions, left_hand, None) {
        return r;
    }
    if tt.by_hand(name) {
        if let Some(lanes) = tt.track(name).and_then(|t| lanes_of_track(net, &t.entries, order).into_iter().collect::<Option<Vec<usize>>>()) {
            return along(net, &lanes, positions, left_hand);
        }
    }
    if let Some(r) = super::kept::way(net, tt, name, order, positions, left_hand) {
        return r;
    }
    super::route::find_via(net, positions, left_hand, super::route::ways_of(tt, name, net, order), &[])
}
