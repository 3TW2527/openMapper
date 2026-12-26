//! How long a bus takes for a trip: driven along the trip's own way metre by metre, by the speed
//! limits (`[rule] speedlimit`), the bends and the stops it calls at, with the wait to be
//! expected at each traffic light its paths obey.

use super::network::Network;
use super::route::Route;

/// The limit of a path without one (km/h), as the game has it.
pub const TOWN: f64 = 50.0;

/// Pulling away at most (m/s²), and what the engine gives at speed (m²/s³: a full bus).
const PULL: f64 = 1.0;
const POWER: f64 = 8.0;
/// Braking for a stop, a bend or a lower limit (m/s²).
const BRAKE: f64 = 1.0;
/// How hard a bend is taken with people standing (m/s²).
const SIDEWAYS: f64 = 1.3;
/// The slowest a bend is taken (m/s).
const CRAWL: f64 = 2.5;
/// The length of the steps the way is driven in (m).
const STEP: f64 = 2.0;
/// Until a bus moves off once its light is green (s).
const START: f64 = 2.0;

/// What a light's program does to a bus that comes at any moment of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    /// The share of its cycle it stops the bus.
    pub red: f64,
    /// The seconds waited, on average over the whole cycle.
    pub wait: f64,
}

impl Light {
    /// From the phases (state, seconds) and the cycle (s; None: the phases' sum). The last
    /// phase lasts until the cycle ends, and the program begins again from the first.
    pub fn of(phases: &[(i32, f32)], cycle: Option<f32>) -> Option<Light> {
        let sum: f64 = phases.iter().map(|p| p.1.max(0.0) as f64).sum();
        let cycle = cycle.map(|c| c as f64).filter(|c| *c > 0.0).unwrap_or(sum);
        if phases.is_empty() || !(cycle > 0.0) {
            return None;
        }
        // (green 6 to 8, dark 12; an amber stops a bus that can still brake)
        let go = |s: i32| (6..9).contains(&s) || s >= 12;
        let mut spans: Vec<(f64, bool)> = Vec::new();
        let mut t = 0.0;
        for (i, p) in phases.iter().enumerate() {
            let end = if i + 1 == phases.len() { cycle } else { (t + p.1.max(0.0) as f64).min(cycle) };
            if end > t {
                spans.push((end - t, go(p.0)));
            }
            t = end;
        }
        // (from a green on, so that a red over the cycle's end is one)
        let Some(first) = spans.iter().position(|s| s.1) else { return None };
        spans.rotate_left(first);
        let (mut red, mut wait, mut run) = (0.0, 0.0, 0.0);
        for (len, go) in spans.into_iter().chain([(0.0, true)]) {
            if go {
                red += run;
                wait += run * run / 2.0;
                run = 0.0;
            } else {
                run += len;
            }
        }
        Some(Light { red: red / cycle, wait: wait / cycle })
    }
}

/// How the bus is driven.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Driving {
    /// The fastest it goes (km/h).
    pub top: f64,
    /// How long it stands at a stop (s).
    pub stop: f64,
    /// What other traffic adds to the time it drives (0.1: a tenth).
    pub traffic: f64,
}

impl Default for Driving {
    fn default() -> Driving {
        Driving { top: 70.0, stop: 20.0, traffic: 0.1 }
    }
}

/// What the time is made of (s).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Estimate {
    /// From leaving each stop to arriving at the next.
    pub legs: Vec<f64>,
    /// Standing at each stop (the first and the last: nothing).
    pub stands: Vec<f64>,
    /// Of the legs: on the move, waiting at lights, and what other traffic costs.
    pub drive: f64,
    pub lights: f64,
    pub traffic: f64,
    /// Lights on the way.
    pub light_count: usize,
}

impl Estimate {
    pub fn total(&self) -> f64 {
        self.legs.iter().chain(&self.stands).sum()
    }

    /// When it leaves each stop (the last: when it is there), minutes after the start.
    pub fn times(&self) -> Vec<f32> {
        let mut t = 0.0;
        let mut out = vec![0.0];
        for (i, l) in self.legs.iter().enumerate() {
            t += l + self.stands.get(i + 1).copied().unwrap_or(0.0);
            out.push((t / 60.0) as f32);
        }
        out
    }
}

/// A piece of the way driven at one go: its length, the fastest it may be driven, and what a
/// light at its start costs.
struct Piece {
    len: f64,
    top: f64,
    light: Option<Light>,
}

/// The time the way `r` takes, calling at the stops `calls` says (None: no way).
pub fn estimate(net: &Network, r: &Route, calls: &[bool], d: &Driving) -> Option<Estimate> {
    let n = r.stops.len();
    if n < 2 || r.legs.len() + 1 != n || calls.len() != n {
        return None;
    }
    // the way between two stops, in pieces; `stop_at`: the piece each stop comes before
    let mut pieces: Vec<Piece> = Vec::new();
    let mut stop_at = vec![0usize];
    for w in r.stops.windows(2) {
        let ((a, sa), (b, sb)) = (w[0], w[1]);
        let mut carry = Some(sa.along);
        for i in a..=b {
            let lane = &net.lanes[r.lanes[i]];
            // (a lane left for the one beside it at its start is not driven)
            if i < b && super::way::beside(net, r.lanes[i], r.lanes[i + 1]) {
                continue;
            }
            let s0 = carry.take().unwrap_or(0.0).min(lane.length());
            let s1 = if i == b { sb.along } else { lane.length() };
            let limit = lane.limit.unwrap_or(TOWN).min(d.top).max(3.0) / 3.6;
            // (a light stands where its path begins)
            let mut light = lane.light.filter(|_| s0 <= 0.0);
            // (a light over several paths in a row is one)
            if light.is_some() && i > a && net.lanes[r.lanes[i - 1]].light.is_some() && net.lanes[r.lanes[i - 1]].key.id == lane.key.id {
                light = None;
            }
            let k = ((s1 - s0) / STEP).ceil().max(1.0) as usize;
            let len = ((s1 - s0) / k as f64).max(0.0);
            for j in 0..k {
                let mid = s0 + len * (j as f64 + 0.5);
                let bend = bend(lane, mid);
                let top = if bend > 1e-4 { limit.min((SIDEWAYS / bend).sqrt().max(CRAWL)) } else { limit };
                pieces.push(Piece { len, top, light: if j == 0 { light } else { None } });
            }
        }
        stop_at.push(pieces.len());
    }
    // how fast it goes at the start of each piece
    let m = pieces.len();
    let mut v = vec![f64::MAX; m + 1];
    for (i, p) in pieces.iter().enumerate() {
        v[i] = v[i].min(p.top);
        v[i + 1] = v[i + 1].min(p.top);
    }
    for (k, &i) in stop_at.iter().enumerate() {
        if calls[k] || k == 0 || k + 1 == n {
            v[i] = 0.0;
        }
    }
    for i in 0..m {
        let pull = PULL.min(POWER / v[i].max(0.1));
        v[i + 1] = v[i + 1].min((v[i] * v[i] + 2.0 * pull * pieces[i].len).sqrt());
    }
    for i in (0..m).rev() {
        v[i] = v[i].min((v[i + 1] * v[i + 1] + 2.0 * BRAKE * pieces[i].len).sqrt());
    }
    let mut e = Estimate { stands: vec![0.0; n], ..Default::default() };
    for k in 0..n - 1 {
        let (mut drive, mut lights) = (0.0, 0.0);
        for i in stop_at[k]..stop_at[k + 1] {
            let p = &pieces[i];
            if p.len > 0.0 {
                drive += p.len * 2.0 / (v[i] + v[i + 1]).max(0.5);
            }
            if let Some(l) = p.light {
                // (stopped, it brakes and pulls away again as well)
                let again = v[i] / 2.0 / BRAKE + pulling_away(v[i]) + START;
                lights += l.wait + l.red * again;
                e.light_count += 1;
            }
        }
        let traffic = drive * d.traffic.max(0.0);
        e.drive += drive;
        e.lights += lights;
        e.traffic += traffic;
        e.legs.push(drive + lights + traffic);
        if k > 0 && calls[k] {
            e.stands[k] = d.stop.max(0.0);
        }
    }
    Some(e)
}

/// The seconds lost getting to speed `v` from standing, against driving at it all along.
fn pulling_away(v: f64) -> f64 {
    let even = POWER / PULL;
    if v <= even {
        return v / 2.0 / PULL;
    }
    let time = even / PULL + (v * v - even * even) / (2.0 * POWER);
    let metres = even * even / (2.0 * PULL) + (v.powi(3) - even.powi(3)) / (3.0 * POWER);
    time - metres / v
}

/// How sharp a lane bends `s` metres along it (1/m).
fn bend(l: &super::network::Lane, s: f64) -> f64 {
    let len = l.length();
    let (a, b, c) = ((s - 4.0).max(0.0), s.clamp(0.0, len), (s + 4.0).min(len));
    if c - a < 2.0 {
        return 0.0;
    }
    let mid = if (b - a).min(c - b) < 0.5 { (a + c) / 2.0 } else { b };
    let (p, q, r) = (l.point_at(a).truncate(), l.point_at(mid).truncate(), l.point_at(c).truncate());
    let (u, w) = (q - p, r - q);
    if u.length() < 0.2 || w.length() < 0.2 {
        return 0.0;
    }
    u.perp_dot(w).atan2(u.dot(w)).abs() / ((c - a) / 2.0)
}

/// Which stops a bus calls at, by how the profile has them served: not at one it drives past
/// (2), or one it only waits at when it is early (3).
pub fn calls(n: usize, p: &omsi_timetable::TripProfile) -> Vec<bool> {
    (0..n).map(|i| !matches!(p.other_stopping.iter().find(|x| x.0 == i as i32).map(|x| x.1), Some(2 | 3))).collect()
}

/// Seconds as a profile's minutes, to the nearest quarter of a minute.
pub fn minutes(s: f64) -> f32 {
    ((s / 15.0).round() / 4.0).max(0.25) as f32
}

/// The profile's time and the time at each stop set to the estimate.
pub fn fix_times(p: &mut omsi_timetable::TripProfile, e: &Estimate) {
    let times = e.times();
    let n = times.len();
    p.man_arr_time.clear();
    p.man_dep_time.clear();
    for (i, t) in times.iter().enumerate().skip(1).take(n.saturating_sub(2)) {
        p.man_dep_time.push((i as i32, (t * 100.0).round() / 100.0));
    }
    p.factor = (times.last().copied().unwrap_or(0.0) * 100.0).round() / 100.0;
}
