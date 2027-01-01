//! New times for many trips at once, reckoned on a copy: what each trip would take, how early the
//! user and how late an AI bus would be, where a bus could wait, how many buses a line needs, and
//! which departures would be missed. Nothing is changed until [`apply`].

use std::collections::{HashMap, HashSet};

use omsi_timetable::{Line, TripProfile};

use super::estimate::{self, Driving, Estimate};
use super::network::Network;
use super::route::Route;
use super::{Timetable, ALL_DAYS};

/// The settings of a trial, kept with the program's own.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Trial {
    pub driving: Driving,
    /// The pace the user drives at, and the one AI buses do.
    pub you: f64,
    pub ai: f64,
}

impl Default for Trial {
    fn default() -> Trial {
        Trial { driving: Driving::default(), you: 0.60, ai: 0.92 }
    }
}

/// More than this early (min) and a stop to wait at is suggested.
const EARLY: f64 = 6.0;
/// The least a bus stands at the end before it goes out again, and what it has in hand there
/// beyond what AI buses take longer (min).
const LAYOVER: f64 = 5.0;
const IN_HAND: f64 = 2.0;
/// Where a bus may wait: from and to which share of the trip, the most boarding, the most calls a
/// day; the next row is for when nothing fits.
const WAITS: [(f64, f64, f64, usize); 3] = [(0.30, 0.85, 3.0, 220), (0.20, 0.95, 5.0, 420), (0.10, 0.97, 9.0, 420)];
const MIDDLE: f64 = 0.55;
const ROOM: f64 = 20.0;
/// Termini nearer than this are one place (m).
const PLACE: f64 = 250.0;

/// Why a trip is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Left {
    NoStops,
    /// It goes by the station links (type 2): no way is drawn for it.
    NoWay,
    Broken,
}

/// A trip's way, reckoned at pace 1.
#[derive(Debug, Clone)]
pub struct Way {
    pub trip: String,
    pub km: f64,
    pub raw: Estimate,
}

/// The way of trip `name` reckoned (`route`: found when it is asked for).
pub fn way(net: &Network, tt: &Timetable, name: &str, d: &Driving, route: impl FnOnce() -> Route) -> Result<Way, Left> {
    let t = tt.trip(name).ok_or(Left::NoStops)?;
    if t.stations.len().max(t.stations_legacy.len()) < 2 {
        return Err(Left::NoStops);
    }
    if !tt.on_track(name) {
        return Err(Left::NoWay);
    }
    let r = route();
    if !r.ok() || r.stops.len() != t.stations.len() {
        return Err(Left::Broken);
    }
    let calls = estimate::calls(t.stations.len(), estimate::shortest(&t.profiles).unwrap_or(&TripProfile::default()));
    let raw = estimate::estimate(net, &r, &calls, &Driving { pace: 1.0, ..*d }, None).ok_or(Left::Broken)?;
    Ok(Way { trip: t.name.clone(), km: r.legs.iter().sum::<f64>() / 1000.0, raw })
}

/// What a stop is like for waiting at.
#[derive(Debug, Clone, Copy, Default)]
pub struct Room {
    pub length: f64,
    /// A terminus or an interchange.
    pub hub: bool,
}

/// A trip with its new time.
#[derive(Debug, Clone)]
pub struct Row {
    pub trip: String,
    pub stops: Vec<i64>,
    pub calls: Vec<bool>,
    pub km: f64,
    /// Minutes after the start at each stop: in the map (its shortest profile), new, driven by the
    /// user and by an AI bus.
    pub now: Vec<f64>,
    pub new: Vec<f64>,
    pub you: Vec<f64>,
    pub ai: Vec<f64>,
    /// The stop it waits at from now on, the one suggested, and whether it has one already.
    pub wait: Option<usize>,
    pub suggested: Option<usize>,
    pub waits_already: bool,
    /// The trip's profiles as they would be.
    pub profiles: Vec<TripProfile>,
}

fn last(v: &[f64]) -> f64 {
    v.last().copied().unwrap_or(0.0)
}

impl Row {
    pub fn now_total(&self) -> f64 {
        last(&self.now)
    }

    /// The new time as it is written.
    pub fn new_total(&self) -> f64 {
        estimate::whole(last(&self.new), self.stops.len())
    }

    /// The new time at each stop as it is written (the last: the trip's).
    pub fn written(&self) -> Vec<f64> {
        let Some(p) = estimate::shortest(&self.profiles) else { return self.new.clone() };
        let n = self.stops.len();
        super::stop_times(n, &[], p).iter().enumerate().map(|(k, x)| if k + 1 == n { x.0 } else { x.1 } as f64).collect()
    }

    pub fn early(&self) -> f64 {
        self.new_total() - last(&self.you)
    }

    pub fn late(&self) -> f64 {
        last(&self.ai) - self.new_total()
    }

    /// Even an AI bus needs longer than the map gives it now.
    pub fn ai_over(&self) -> bool {
        last(&self.ai) > self.now_total()
    }
}

/// How often a bus calls at each stop on the busiest day.
pub fn calls_a_day(tt: &Timetable) -> HashMap<i64, usize> {
    let stops: HashMap<String, &[i64]> = tt.trips.iter().map(|t| (t.name.to_lowercase(), t.stations.as_slice())).collect();
    let mut days: HashMap<i64, [usize; 7]> = HashMap::new();
    for t in tt.lines.iter().flat_map(|l| &l.tours) {
        let on: Vec<usize> = (0..7).filter(|d| runs(&t.extra, *d)).collect();
        for id in t.trips.iter().filter_map(|x| stops.get(&x.trip.to_lowercase())).flat_map(|s| s.iter()) {
            on.iter().for_each(|&d| days.entry(*id).or_default()[d] += 1);
        }
    }
    days.into_iter().map(|(id, d)| (id, d.into_iter().max().unwrap_or(0))).collect()
}

/// A tour runs on weekday `day` (0: Monday) of an ordinary school week.
fn runs(mask: &str, day: usize) -> bool {
    let m = mask.trim().parse::<i32>().unwrap_or(ALL_DAYS);
    m & (1 << day) != 0 && (m & (1 << 9) != 0 || m & (1 << 8) == 0)
}

/// The stop a bus that would be early best waits at.
fn suggest(row: &Row, riders: f64, room: &dyn Fn(i64) -> Room, calls: &HashMap<i64, usize>) -> Option<usize> {
    let n = row.stops.len();
    let whole = last(&row.new);
    WAITS.iter().find_map(|&(from, to, most, often)| {
        (1..n.saturating_sub(1))
            .filter(|&k| row.calls[k])
            .filter_map(|k| {
                let share = row.new[k] / whole;
                let r = room(row.stops[k]);
                let busy = calls.get(&row.stops[k]).copied().unwrap_or(0) > often;
                let fits = (from..=to).contains(&share) && riders <= most && r.length >= ROOM && (r.hub || !busy);
                fits.then_some((!r.hub, (share - MIDDLE).abs(), k))
            })
            .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|x| x.2)
    })
}

/// What trip `w` becomes. `chosen`: the stop to wait at as the user has it (Some(None): none).
pub fn row(tt: &Timetable, w: &Way, trial: &Trial, chosen: Option<Option<usize>>, room: &dyn Fn(i64) -> Room, calls_at: &HashMap<i64, usize>) -> Option<Row> {
    let t = tt.trip(&w.trip)?;
    let n = t.stations.len();
    let standard = [TripProfile { name: "standard".into(), factor: 10.0, ..Default::default() }];
    let profiles = if t.profiles.is_empty() { &standard[..] } else { &t.profiles[..] };
    let p = estimate::shortest(profiles)?;
    if w.raw.legs.len() + 1 != n {
        return None;
    }
    let calls = estimate::calls(n, p);
    let mut raw = w.raw.clone();
    raw.stand(&calls, &trial.driving, None);
    let new = raw.paced(trial.driving.pace);
    let now = super::stop_times(n, &[], p);
    let waits_already = estimate::timed_stop(p).is_some();
    let mut row = Row {
        trip: t.name.clone(),
        stops: t.stations.clone(),
        calls,
        km: w.km,
        now: now.iter().enumerate().map(|(k, x)| if k + 1 == n { x.0 } else { x.1 } as f64).collect(),
        new: new.times(),
        you: raw.paced(trial.you).times(),
        ai: raw.paced(trial.ai).times(),
        wait: None,
        suggested: None,
        waits_already,
        profiles: profiles.to_vec(),
    };
    if !waits_already {
        row.suggested = if row.early() > EARLY { suggest(&row, trial.driving.riders, room, calls_at) } else { None };
        row.wait = chosen.unwrap_or(row.suggested);
    }
    estimate::fix_all(&mut row.profiles, &new, row.wait);
    Some(row)
}

/// A departure a bus would be late for: after which trip of which tour, and by how much.
#[derive(Debug, Clone, PartialEq)]
pub struct Late {
    pub line: String,
    pub tour: String,
    pub trip: String,
    pub next: String,
    pub departure: f32,
    pub minutes: f64,
}

/// A trip's minutes by profile, as they would be (None: as the map has them).
pub type Minutes<'a> = &'a dyn Fn(&str, usize) -> Option<f64>;

fn in_map(tt: &Timetable, trip: &str, profile: usize) -> f64 {
    tt.trip(trip).and_then(|t| t.profiles.get(profile).or(t.profiles.first())).map(|p| p.factor as f64).filter(|f| *f > 0.0).unwrap_or(10.0)
}

/// The departures missed because a trip before them takes longer.
pub fn late(tt: &Timetable, new: Minutes) -> Vec<Late> {
    let mut out = Vec::new();
    for l in &tt.lines {
        for t in &l.tours {
            for w in t.trips.windows(2) {
                let k = w[0].profile.max(0) as usize;
                let (was, Some(takes)) = (in_map(tt, &w[0].trip, k), new(&w[0].trip, k)) else { continue };
                let over = w[0].departure as f64 + takes - w[1].departure as f64;
                if takes > was && over > 0.01 {
                    out.push(Late { line: l.name.clone(), tour: t.number.trim().to_string(), trip: w[0].trip.clone(), next: w[1].trip.clone(), departure: w[1].departure, minutes: over });
                }
            }
        }
    }
    out.sort_by(|a, b| b.minutes.total_cmp(&a.minutes));
    out
}

/// Which ends of a line's trips are one place: the same stop, stops near one another, and those a
/// tour of the line goes on from already.
fn places(tt: &Timetable, l: &Line, at: &dyn Fn(i64) -> Option<glam::DVec3>) -> HashMap<String, (usize, usize)> {
    let mut ids: Vec<i64> = Vec::new();
    let mut ends: HashMap<String, (usize, usize)> = HashMap::new();
    for x in l.tours.iter().flat_map(|t| &t.trips) {
        let key = x.trip.to_lowercase();
        if ends.contains_key(&key) {
            continue;
        }
        let Some((a, b)) = tt.trip(&x.trip).and_then(|t| Some((*t.stations.first()?, *t.stations.last()?))) else { continue };
        let mut of = |id: i64| ids.iter().position(|i| *i == id).unwrap_or_else(|| {
            ids.push(id);
            ids.len() - 1
        });
        let e = (of(a), of(b));
        ends.insert(key, e);
    }
    let mut same: Vec<usize> = (0..ids.len()).collect();
    fn root(same: &[usize], mut i: usize) -> usize {
        while same[i] != i {
            i = same[i];
        }
        i
    }
    let spots: Vec<_> = ids.iter().map(|id| at(*id)).collect();
    for i in 0..ids.len() {
        for j in 0..i {
            if spots[i].zip(spots[j]).is_some_and(|(p, q)| (p - q).truncate().length() < PLACE) {
                let (a, b) = (root(&same, i), root(&same, j));
                same[a] = b;
            }
        }
    }
    for w in l.tours.iter().flat_map(|t| t.trips.windows(2)) {
        if let (Some(a), Some(b)) = (ends.get(&w[0].trip.to_lowercase()), ends.get(&w[1].trip.to_lowercase())) {
            let (a, b) = (root(&same, a.1), root(&same, b.0));
            same[a] = b;
        }
    }
    ends.into_iter().map(|(k, (a, b))| (k, (root(&same, a), root(&same, b)))).collect()
}

/// The buses line `l` needs on each weekday, were its tours linked anew: a bus stands at the end
/// five minutes or as long as an AI bus may be late, then takes the first departure there.
pub fn buses(tt: &Timetable, l: &Line, new: Minutes, ai: &dyn Fn(&str) -> Option<f64>, at: &dyn Fn(i64) -> Option<glam::DVec3>) -> [usize; 7] {
    let ends = places(tt, l, at);
    let mut out = [0; 7];
    for day in 0..7 {
        // (departure, minutes, layover, from, to)
        let mut deps: Vec<(f64, f64, f64, usize, usize)> = Vec::new();
        for x in l.tours.iter().filter(|t| runs(&t.extra, day)).flat_map(|t| &t.trips) {
            let Some(&(a, b)) = ends.get(&x.trip.to_lowercase()) else { continue };
            let k = x.profile.max(0) as usize;
            let takes = new(&x.trip, k).unwrap_or_else(|| in_map(tt, &x.trip, k));
            let rest = ai(&x.trip).map_or(LAYOVER, |m| (m - takes + IN_HAND).max(LAYOVER));
            deps.push((x.departure as f64, takes, rest, a, b));
        }
        deps.sort_by(|a, b| a.0.total_cmp(&b.0));
        // (each bus: first out, last in, ready again, where)
        let mut fleet: Vec<(f64, f64, f64, usize)> = Vec::new();
        for (dep, takes, rest, from, to) in deps {
            let there = dep + takes;
            match fleet.iter_mut().filter(|b| b.3 == from && b.2 <= dep + 1e-6).min_by(|a, b| a.2.total_cmp(&b.2)) {
                Some(b) => (b.1, b.2, b.3) = (there, there + rest, to),
                None => fleet.push((dep, there, there + rest, to)),
            }
        }
        out[day] = fleet.iter().map(|b| fleet.iter().filter(|o| o.0 <= b.0 && b.0 < o.1).count()).max().unwrap_or(0);
    }
    out
}

/// The new times of these trips written into the timetable. How many changed.
pub fn apply(tt: &mut Timetable, rows: &[&Row]) -> usize {
    let mut done = HashSet::new();
    for r in rows {
        let Some(t) = tt.trip_mut(&r.trip).filter(|t| t.stations == r.stops && t.profiles != r.profiles) else { continue };
        t.profiles = r.profiles.clone();
        if done.insert(r.trip.to_lowercase()) {
            tt.touch_trip(&r.trip);
        }
    }
    done.len()
}

/// A field of a table in a text file.
pub fn field(s: &str) -> String {
    let s = s.trim();
    if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}
