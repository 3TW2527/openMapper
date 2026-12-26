//! Where a trip's stops lie on its track: the `[station]` rows (type 1) OMSI 2 keeps in a
//! `.ttp` for a trip that drives its own `.ttr`. A trip made here is written so; one read as
//! `[station_typ2]` (it goes by the station links) stays that.
//!
//! The rows are made anew on each save from the trip's stops, its track and the stop list,
//! so a stop renamed or a tile taken away is right in them.

use omsi_timetable::Trip;

use super::{key, track_name, Timetable};

/// The line such a trip carries in its header (passed over by OMSI 2 and openOMSI): its
/// stops can be changed here, where those of a trip another program placed are left alone.
pub const PLACED: &str = "Stops placed on the track by openMapper";

/// A stop on the trip's track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// The track entry it is served from.
    pub entry: usize,
    /// Its distance off that path (m), to the right of the way it is driven; left: negative.
    pub off: f64,
    /// Its distance along that path (m).
    pub along: f64,
}

/// A trip's file, the stops as `[station]` rows where they lie on its track.
pub(crate) fn trip_file(tt: &Timetable, t: &Trip) -> String {
    if !tt.placed.contains_key(&key(&t.name)) {
        return super::trip_text(t);
    }
    match rows(tt, t) {
        Some(stations_legacy) => super::trip_text_of(&Trip { display_name: t.name.clone(), stations: Vec::new(), stations_legacy, ..t.clone() }, true),
        // (no way found yet: the stops alone, and rows once there is one)
        None => super::trip_text_of(t, true),
    }
}

/// The `[station]` rows: the stop, its track entry, its name and tile, the distances off the
/// path, from the start of the track and along the path, and the stop's waiting minutes.
fn rows(tt: &Timetable, t: &Trip) -> Option<Vec<Vec<String>>> {
    let placed = tt.placed.get(&key(&t.name))?;
    if placed.is_empty() || placed.len() != t.stations.len() {
        return None;
    }
    let track = tt.tracks.iter().find(|x| track_name(x).eq_ignore_ascii_case(&t.name))?;
    let len = |i: usize| track.entries[i].values.get(4).copied().unwrap_or(0.0);
    let mut out = Vec::with_capacity(placed.len());
    let mut last = f64::MIN;
    for (id, p) in t.stations.iter().zip(placed) {
        let stop = tt.stops.iter().find(|s| s.object_id == *id)?;
        if p.entry >= track.entries.len() {
            return None;
        }
        // (OMSI 2's editor leaves the path before the stop's own out of the distance: so do
        // we, but where that would put a stop before the last one)
        let whole: f64 = (0..p.entry).map(len).sum::<f64>() + p.along;
        let omsi = if p.entry > 0 { whole - len(p.entry - 1) } else { whole };
        let dist = if omsi > last { omsi } else { whole };
        last = dist;
        out.push(vec![id.to_string(), p.entry.to_string(), stop.name.trim().to_string(), stop.group.to_string(), format!("{:.3}", p.off), format!("{dist:.3}"), format!("{:.3}", p.along), format!("{:.3}", stop.params[0])]);
    }
    Some(out)
}

/// A trip as read, its stops made changeable again if it was placed here: where they lie.
fn read(t: &mut Trip) -> Option<Vec<Placed>> {
    if !super::header_says(&t.path, "[trip]", PLACED) {
        return None;
    }
    if t.stations_legacy.is_empty() {
        return Some(Vec::new());
    }
    if !t.stations.is_empty() || !t.display_name.eq_ignore_ascii_case(&t.name) {
        return None;
    }
    let num = |r: &[String], i: usize| r.get(i).and_then(|v| v.trim().parse::<f64>().ok());
    let rows: Option<Vec<(i64, Placed)>> = t
        .stations_legacy
        .iter()
        .map(|r| Some((r.first()?.trim().parse().ok()?, Placed { entry: r.get(1)?.trim().parse().ok()?, off: num(r, 4)?, along: num(r, 6)? })))
        .collect();
    let (ids, placed) = rows?.into_iter().unzip();
    t.stations = ids;
    t.stations_legacy.clear();
    t.display_name.clear();
    Some(placed)
}

impl Timetable {
    /// A trip read from a file, in place of one of its name.
    pub(crate) fn put_read_trip(&mut self, mut t: Trip) {
        self.trips.retain(|x| !x.name.eq_ignore_ascii_case(&t.name));
        match read(&mut t) {
            Some(p) => self.placed.insert(key(&t.name), p),
            None => self.placed.remove(&key(&t.name)),
        };
        self.trips.push(t);
    }

    /// The trips with their stops on a track name the stops and their tiles: written again.
    pub(super) fn touch_placed(&mut self) {
        self.changed.extend(self.placed.keys().map(|k| format!("{k}.ttp")));
    }
}
