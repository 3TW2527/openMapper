//! Waypoints of a trip: paths its way must take between two of its stops, the rest found
//! along the roads as ever. They steer the search while the map is open; what is saved is the
//! track found, which is all OMSI 2 knows of.

use super::network::{Network, PathKey};
use super::{key, Timetable};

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

/// The waypoints as lanes to route over: after which stop, and the ways along the path (a
/// path gone from the map is passed over).
pub fn lanes(net: &Network, vias: &[Via]) -> Vec<(usize, Vec<usize>)> {
    vias.iter().filter_map(|v| net.by_key.get(&v.path).filter(|l| !l.is_empty()).map(|l| (v.after, l.clone()))).collect()
}
