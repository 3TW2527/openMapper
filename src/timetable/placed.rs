//! Where a trip's stops lie on its track: the `[station]` rows (type 1) OMSI 2 keeps in a
//! `.ttp` for a trip that drives its own `.ttr`. A trip made here is written so, and so is one
//! read so (see [`super::kept`]); one read as `[station_typ2]` (it goes by the station links)
//! stays that.
//!
//! The rows of a trip made here are made anew on each save from the trip's stops, its track and
//! the stop list, so a stop renamed or a tile taken away is right in them.

use omsi_timetable::Trip;

use super::kept::{Kept, Read};
use super::{key, Timetable};

/// The line such a trip carries in its header (passed over by OMSI 2 and openOMSI): its way
/// follows the roads when they change, where that of a trip another program placed is left
/// alone until the trip itself is edited.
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
    let kept = tt.kept.get(&key(&t.name));
    let track = tt.track_of(&t.name).to_string();
    if let Some(k) = kept.filter(|k| k.as_read(&t.stations)) {
        let display_name = if k.nameless { String::new() } else { track };
        return super::trip_text_of(&Trip { display_name, stations: Vec::new(), stations_legacy: k.read.rows.clone(), ..t.clone() }, false);
    }
    match rows(tt, t) {
        Some(stations_legacy) => super::trip_text_of(&Trip { display_name: track, stations: Vec::new(), stations_legacy, ..t.clone() }, kept.is_none_or(|k| k.marked || k.strict)),
        // (no way found yet: the stops alone, and rows once there is one)
        None => super::trip_text_of(t, true),
    }
}

/// The `[station]` rows: the stop, its track entry, its name and tile, the distances off the
/// path, from the start of the track and along the path, and the stop's waiting minutes.
pub(super) fn rows(tt: &Timetable, t: &Trip) -> Option<Vec<Vec<String>>> {
    let placed = tt.placed.get(&key(&t.name))?;
    if placed.is_empty() || placed.len() != t.stations.len() {
        return None;
    }
    let track = tt.track(&t.name)?;
    // (a stop it had when it was read keeps what its row says of it)
    let kept = tt.kept.get(&key(&t.name)).filter(|k| !k.marked).map(|k| &k.read);
    let had = kept.map(|r| super::kept::paired(&r.ids, &t.stations)).unwrap_or_default();
    let len = |i: usize| track.entries[i].values.get(4).copied().unwrap_or(0.0);
    let mut out = Vec::with_capacity(placed.len());
    let mut last = f64::MIN;
    for (i, (id, p)) in t.stations.iter().zip(placed).enumerate() {
        let row = kept.and_then(|r| r.rows.get((*had.get(i)?)?));
        let (name, tile, wait) = match (tt.stops.iter().find(|s| s.object_id == *id), row) {
            (Some(s), row) => (s.name.trim().to_string(), s.group.to_string(), row.map(|r| r[7].clone()).unwrap_or_else(|| format!("{:.3}", s.params[0]))),
            (None, Some(r)) => (r[2].clone(), r[3].clone(), r[7].clone()),
            (None, None) => return None,
        };
        if p.entry >= track.entries.len() {
            return None;
        }
        // (OMSI 2's editor leaves the path before the stop's own out of the distance: so do
        // we, but where that would put a stop before the last one)
        let whole: f64 = (0..p.entry).map(len).sum::<f64>() + p.along;
        let omsi = if p.entry > 0 { whole - len(p.entry - 1) } else { whole };
        let dist = if omsi > last { omsi } else { whole };
        last = dist;
        out.push(vec![id.to_string(), p.entry.to_string(), name, tile, format!("{:.3}", p.off), format!("{dist:.3}"), format!("{:.3}", p.along), wait]);
    }
    Some(out)
}

/// A trip as read, its stops made changeable: where they lie, and what its file had (None: a
/// trip of station links, or rows that cannot be made out).
fn read(t: &mut Trip) -> Option<(Vec<Placed>, Option<Kept>)> {
    let marked = super::header_says(&t.path, "[trip]", PLACED);
    if t.stations_legacy.is_empty() {
        return marked.then(Default::default);
    }
    if !t.stations.is_empty() {
        return None;
    }
    let num = |r: &[String], i: usize| r.get(i).and_then(|v| v.trim().parse::<f64>().ok());
    let rows: Option<Vec<(i64, Placed)>> = t
        .stations_legacy
        .iter()
        .map(|r| Some((r.first()?.trim().parse().ok()?, Placed { entry: r.get(1)?.trim().parse().ok()?, off: num(r, 4)?, along: num(r, 6).filter(|_| r.len() >= 8)? })))
        .collect();
    let (ids, placed): (Vec<i64>, Vec<Placed>) = rows?.into_iter().unzip();
    let rows = std::mem::take(&mut t.stations_legacy);
    let track = std::mem::take(&mut t.display_name);
    t.stations = ids.clone();
    let kept = Kept {
        read: std::sync::Arc::new(Read { rows, ids, placed: placed.clone(), entries: Vec::new() }),
        nameless: track.trim().is_empty(),
        track: Some(track).filter(|n| !n.trim().is_empty() && !n.eq_ignore_ascii_case(&t.name)),
        marked,
        ..Default::default()
    };
    Some((placed, Some(kept)))
}

impl Timetable {
    /// A trip read from a file, in place of one of its name (its track is taken up by
    /// [`Timetable::keep_tracks`] once the tracks are read too).
    pub(crate) fn put_read_trip(&mut self, mut t: Trip) {
        self.trips.retain(|x| !x.name.eq_ignore_ascii_case(&t.name));
        let k = key(&t.name);
        self.placed.remove(&k);
        self.kept.remove(&k);
        if let Some((placed, kept)) = read(&mut t) {
            self.placed.insert(k.clone(), placed);
            if let Some(kept) = kept {
                self.kept.insert(k, kept);
            }
        }
        self.trips.push(t);
    }

    /// The trips with their stops on a track name the stops and their tiles: written again (not
    /// those whose rows are kept as read, which follow the stops one by one).
    pub(super) fn touch_placed(&mut self) {
        let names: Vec<String> = self.placed.keys().filter(|k| self.kept.get(*k).is_none_or(|b| b.marked || b.moved)).map(|k| format!("{k}.ttp")).collect();
        self.changed.extend(names);
    }
}
