//! How long a bus takes for a trip: driven along the trip's own way metre by metre, by the speed
//! limits (`[rule] speedlimit`), the bends and the stops it calls at, with the wait to be
//! expected at each traffic light its paths obey.

use omsi_timetable::TripProfile;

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

/// How the bus is driven, and how long it stands.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Driving {
    /// The fastest it goes (km/h).
    pub top: f64,
    /// What other traffic adds to the time it drives (0.1: a tenth).
    pub traffic: f64,
    /// The time between the stops, lights and traffic with it, against the one reckoned (1: as
    /// reckoned).
    pub pace: f64,
    /// How long it stands at a stop (s), and how much longer for each who boards.
    pub stop: f64,
    pub board: f64,
    /// How many board at each stop, where nothing better is known.
    pub riders: f64,
}

impl Default for Driving {
    fn default() -> Driving {
        Driving { top: 70.0, traffic: 0.1, pace: 0.76, stop: 8.0, board: 2.0, riders: 2.5 }
    }
}

impl Driving {
    /// As it was reckoned before there was a pace.
    #[cfg(test)]
    pub fn before() -> Driving {
        Driving { pace: 1.0, stop: 20.0, board: 0.0, ..Default::default() }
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

    /// The same way at another pace: `by` times what it is now, standing at the stops as long.
    pub fn paced(&self, by: f64) -> Estimate {
        Estimate { legs: self.legs.iter().map(|l| l * by).collect(), stands: self.stands.clone(), drive: self.drive * by, lights: self.lights * by, traffic: self.traffic * by, light_count: self.light_count }
    }

    /// Standing at the stops between the first and the last it calls at (`riders`: how many board
    /// at each; None: as `d` says for all).
    pub fn stand(&mut self, calls: &[bool], d: &Driving, riders: Option<&[f64]>) {
        let n = calls.len();
        self.stands = (0..n).map(|k| if k == 0 || k + 1 == n || !calls[k] { 0.0 } else { (d.stop + d.board * riders.and_then(|r| r.get(k)).copied().unwrap_or(d.riders)).max(0.0) }).collect();
    }

    /// When it leaves each stop (the last: when it is there), minutes after the start.
    pub fn times(&self) -> Vec<f64> {
        let mut t = 0.0;
        let mut out = vec![0.0];
        for (i, l) in self.legs.iter().enumerate() {
            t += l + self.stands.get(i + 1).copied().unwrap_or(0.0);
            out.push(t / 60.0);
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

/// The time the way `r` takes, calling at the stops `calls` says, `riders` boarding at each
/// (None: as `d` has it). None: no way.
pub fn estimate(net: &Network, r: &Route, calls: &[bool], d: &Driving, riders: Option<&[f64]>) -> Option<Estimate> {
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
    let mut e = Estimate::default();
    e.stand(calls, d, riders);
    let pace = d.pace.max(0.0);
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
        (drive, lights) = (drive * pace, lights * pace);
        let traffic = drive * d.traffic.max(0.0);
        e.drive += drive;
        e.lights += lights;
        e.traffic += traffic;
        e.legs.push(drive + lights + traffic);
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
pub fn calls(n: usize, p: &TripProfile) -> Vec<bool> {
    (0..n).map(|i| !matches!(p.other_stopping.iter().find(|x| x.0 == i as i32).map(|x| x.1), Some(2 | 3))).collect()
}

/// Minutes to the nearest quarter.
fn quarter(m: f64) -> f64 {
    (m * 4.0).round() / 4.0
}

/// A trip's time as it is written: whole minutes, a quarter for each stop at the least.
pub fn whole(minutes: f64, stops: usize) -> f64 {
    minutes.round().max((stops.saturating_sub(1) as f64 / 4.0).ceil()).max(1.0)
}

/// The profile's time and the time at each stop set to the estimate, `by` times as long (a
/// profile slower than the trip's first stays so). The trip is rounded to whole minutes, the stops
/// to quarters, each later than the one before. How the stops are served stays; `wait`: a stop
/// made a timed one. What rounding adds to the trip is stood off at the timed stop.
pub fn fix_times(p: &mut TripProfile, e: &Estimate, by: f64, wait: Option<usize>) {
    let times: Vec<f64> = e.times().iter().map(|t| t * by).collect();
    let n = times.len();
    if n < 2 {
        return;
    }
    let total = whole(times[n - 1], n);
    let timed = wait.or_else(|| timed_stop(p)).filter(|k| *k > 0 && k + 1 < n);
    let spare = (total - times[n - 1]).max(0.0);
    let mut at: Vec<f64> = (0..n).map(|k| quarter(times[k] + if timed.is_some_and(|t| k >= t) { spare } else { 0.0 })).collect();
    for k in 1..n {
        at[k] = at[k].max(at[k - 1] + 0.25);
    }
    for k in 1..n {
        at[k] = at[k].min(total - 0.25 * (n - 1 - k) as f64);
    }
    p.man_arr_time.clear();
    p.man_dep_time = (1..n - 1).map(|k| (k as i32, at[k] as f32)).collect();
    p.factor = total as f32;
    if let Some(k) = wait.filter(|k| *k > 0 && k + 1 < n) {
        // (there before it leaves, and never before it left the last stop)
        let there = quarter(times[k] - e.stands[k] / 60.0).min(at[k] - 0.25).max(at[k - 1]);
        p.man_arr_time.push((k as i32, there as f32));
        p.other_stopping.retain(|x| x.0 != k as i32);
        p.other_stopping.push((k as i32, 4));
        p.other_stopping.sort_by_key(|x| x.0);
    }
}

/// The stop a bus that is early waits at for its time, where the profile names one.
pub fn timed_stop(p: &TripProfile) -> Option<usize> {
    p.other_stopping.iter().find(|x| matches!(x.1, 3 | 4)).and_then(|x| usize::try_from(x.0).ok())
}

/// The shortest of a trip's profiles: the one an estimate is for, the others keep their ratio to it.
pub fn shortest(profiles: &[TripProfile]) -> Option<&TripProfile> {
    profiles.iter().filter(|p| p.factor > 0.0).min_by(|a, b| a.factor.total_cmp(&b.factor))
}

/// The estimate taken for a trip's profiles: at every stop, or only for the trip, the times fixed
/// at its stops staying.
pub fn take(profiles: &mut [TripProfile], e: &Estimate, stops: bool) {
    if stops {
        return fix_all(profiles, e, None);
    }
    let Some(short) = shortest(profiles).map(|p| p.factor as f64) else { return };
    for p in profiles {
        let by = if p.factor > 0.0 { p.factor as f64 / short } else { 1.0 };
        super::profile::set_total(p, e.legs.len() + 1, whole(e.total() / 60.0 * by, 0) as f32);
    }
}

/// All profiles of a trip set to the estimate, each as much longer than the shortest as it was.
pub fn fix_all(profiles: &mut [TripProfile], e: &Estimate, wait: Option<usize>) {
    let Some(short) = shortest(profiles).map(|p| p.factor as f64) else { return };
    for p in profiles {
        let by = if p.factor > 0.0 { p.factor as f64 / short } else { 1.0 };
        fix_times(p, e, by, wait);
    }
}
