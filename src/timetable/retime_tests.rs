//! Trip times by the formula, and a trial of many at once.

use std::collections::HashMap;

use omsi_timetable::TripProfile;

use super::estimate::{self, Driving, Estimate};
use super::retime::{self, Left, Room, Trial};
use super::network::{Files, Network};
use super::tests::{authored, road_net, stand};
use super::*;

const CHECK: &str = include_str!("trip_time_check_values.csv");

/// A line of the check values: trip, called at, seconds to the stop, riders, and the minutes at
/// departure: new, the user's, an AI bus's.
type Check = (String, bool, f64, f64, [f64; 3]);

fn check_values() -> Vec<Vec<Check>> {
    let mut out: Vec<Vec<Check>> = Vec::new();
    for l in CHECK.lines().skip(1).filter(|l| !l.trim().is_empty()) {
        let v: Vec<&str> = l.trim().split(',').collect();
        let n = |i: usize| v[i].parse::<f64>().unwrap();
        let row = (v[0].to_string(), v[2] == "1", n(3), n(4), [n(6), n(7), n(8)]);
        match out.last_mut().filter(|t| t[0].0 == row.0) {
            Some(t) => t.push(row),
            None => out.push(vec![row]),
        }
    }
    out
}

fn profile(factor: f32, other: &[(i32, i32)]) -> TripProfile {
    TripProfile { name: format!("{factor}"), factor, other_stopping: other.to_vec(), ..Default::default() }
}

fn plain(legs: &[f64], calls: &[bool], d: &Driving) -> Estimate {
    let mut e = Estimate { legs: legs.iter().map(|l| l * d.pace).collect(), ..Default::default() };
    e.stand(calls, d, None);
    e
}

/// The worked examples, stop by stop, to a fiftieth of a minute.
#[test]
fn the_formula_gives_the_check_values() {
    let trips = check_values();
    assert_eq!((trips.len(), trips.iter().map(|t| t.len()).sum::<usize>()), (8, 160));
    let trial = Trial::default();
    for t in &trips {
        let calls: Vec<bool> = t.iter().map(|r| r.1).collect();
        let riders: Vec<f64> = t.iter().map(|r| r.3).collect();
        let mut raw = Estimate { legs: t[1..].iter().map(|r| r.2).collect(), ..Default::default() };
        raw.stand(&calls, &trial.driving, Some(&riders));
        for (i, pace) in [trial.driving.pace, trial.you, trial.ai].into_iter().enumerate() {
            for (k, m) in raw.paced(pace).times().iter().enumerate() {
                assert!((m - t[k].4[i]).abs() <= 0.02, "{} stop {} pace {pace}: {m:.3}, not {}", t[0].0, k + 1, t[k].4[i]);
            }
        }
    }
}

#[test]
fn old_settings_give_the_old_time_and_the_parts_add_up() {
    let net = road_net();
    let r = route::find(&net, &[stand(1), stand(2), stand(3)], false, None);
    let of = |calls: &[bool], d: &Driving| estimate::estimate(&net, &r, calls, d, None).unwrap();
    let (all, past) = ([true; 3], [true, false, true]);
    let old = of(&all, &Driving::before());
    // (as it was reckoned: every leg whole, 20 s at the stop between)
    assert_eq!(old.stands, [0.0, 20.0, 0.0]);
    let new = of(&all, &Driving::default());
    for (a, b) in old.legs.iter().zip(&new.legs) {
        assert!((a * 0.76 - b).abs() < 1e-9);
    }
    assert_eq!(new.stands, [0.0, 13.0, 0.0]);
    for e in [&old, &new, &of(&past, &Driving::default())] {
        assert!((e.drive + e.lights + e.traffic + e.stands.iter().sum::<f64>() - e.total()).abs() < 1e-9, "{e:?}");
    }
    // a stop driven past costs nothing: no standing, and no more than the way without it
    let free = estimate::estimate(&net, &route::find(&net, &[stand(1), stand(3)], false, None), &[true; 2], &Driving::default(), None).unwrap();
    let e = of(&past, &Driving::default());
    assert_eq!(e.stands, [0.0; 3]);
    assert!((e.total() - free.total()).abs() < 0.5, "{} {}", e.total(), free.total());
}

#[test]
fn profiles_keep_their_ratio_and_stops_their_kind() {
    let d = Driving::default();
    let kinds = [(1, 2), (2, 4), (3, 3), (4, 1)];
    let mut p = vec![profile(30.0, &kinds), profile(20.0, &kinds), profile(25.0, &kinds)];
    let e = plain(&[300.0; 6], &estimate::calls(7, &p[0]), &d);
    estimate::fix_all(&mut p, &e, None);
    let m = e.total() / 60.0;
    assert_eq!(p.iter().map(|p| p.factor as f64).collect::<Vec<_>>(), [(m * 1.5).round(), m.round(), (m * 1.25).round()]);
    assert!(p.iter().all(|p| p.other_stopping == kinds));
    // only the trip's: the times at the stops stay
    let fixed = p[1].man_dep_time.clone();
    estimate::take(&mut p, &plain(&[600.0; 6], &[true; 7], &d), false);
    assert_eq!(p[1].man_dep_time, fixed);
    assert!((p[0].factor / p[1].factor - 1.5).abs() < 0.03);
}

#[test]
fn times_never_go_backwards() {
    let d = Driving::default();
    for (legs, wait) in [(vec![2.0; 1], None), (vec![1.0; 12], None), (vec![1.0; 12], Some(5)), (vec![40.0, 1.0, 1.0, 1.0, 3.0], Some(3)), (vec![200.0, 0.0, 0.0, 900.0, 31.0], Some(2)), (vec![10.0, 20.0, 10.0], None)] {
        let n = legs.len() + 1;
        let mut p = profile(10.0, &[]);
        estimate::fix_times(&mut p, &plain(&legs, &vec![true; n], &d), 1.0, wait);
        assert!(p.factor >= 1.0 && p.factor.fract() == 0.0, "{legs:?} {p:?}");
        let mut last = 0.0;
        for (_, t) in p.man_dep_time.iter().copied().chain([(0, p.factor)]) {
            assert!(t >= last + 0.25 && (t * 4.0).fract() == 0.0, "{legs:?} {p:?}");
            last = t;
        }
        if let Some(k) = wait {
            let (a, b) = (p.man_arr_time[0], p.man_dep_time[k - 1]);
            assert!(a.0 == k as i32 && a.1 < b.1 && a.1 >= p.man_dep_time[k - 2].1, "{p:?}");
            assert_eq!(p.other_stopping, [(k as i32, 4)]);
        }
    }
}

/// The trips of `authored` tried, by their own ways.
fn tried(tt: &Timetable) -> (Vec<retime::Way>, Vec<(String, Left)>) {
    let net = road_net();
    let (mut ways, mut left) = (Vec::new(), Vec::new());
    for t in &tt.trips {
        let pos: Vec<_> = t.stations.iter().map(|id| stand(*id)).collect();
        match retime::way(&net, tt, &t.name, &Driving::default(), || way::of_trip(&net, tt, &t.name, &[(0, 0)], &pos, false)) {
            Ok(w) => ways.push(w),
            Err(l) => left.push((t.name.clone(), l)),
        }
    }
    (ways, left)
}

#[test]
fn a_trial_changes_nothing_until_it_is_applied() {
    let (out, mut tt) = authored("retime-apply");
    let files = |tt: &Timetable| -> Vec<(String, Vec<u8>)> {
        let mut tt = tt.clone();
        save_to(&mut tt, &out, &[(0, 0)]).unwrap();
        let mut v: Vec<_> = std::fs::read_dir(out.join("TTData")).unwrap().flatten().map(|e| (e.file_name().to_string_lossy().to_string(), std::fs::read(e.path()).unwrap())).collect();
        v.sort();
        v
    };
    // (all files written by openMapper, as an undo writes them)
    let read = tt.clone();
    tt.restored(&read);
    let was = files(&tt);
    let before = tt.clone();
    let (ways, left) = tried(&tt);
    assert!(left.is_empty() && ways.len() == 2, "{left:?}");
    let room = |_: i64| Room { length: 30.0, hub: false };
    let rows: Vec<_> = ways.iter().map(|w| retime::row(&tt, w, &Trial::default(), None, &room, &HashMap::new()).unwrap()).collect();
    // (worked out, and not applied: the window closed)
    assert!(tt.same_content(&before) && tt.edit == before.edit);
    assert!(files(&tt) == was);
    let n = retime::apply(&mut tt, &rows.iter().collect::<Vec<_>>());
    assert_eq!(n, 2);
    assert!(!tt.same_content(&before) && files(&tt) != was);
    for r in &rows {
        assert_eq!(tt.trip(&r.trip).unwrap().profiles[0].factor as f64, r.new_total());
    }
    assert_eq!(retime::apply(&mut tt, &rows.iter().collect::<Vec<_>>()), 0, "the same again changes nothing");
    // undone, as the history does it
    let mut back = before.clone();
    back.restored(&tt);
    assert!(files(&back) == was);
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn a_trip_without_a_way_is_listed() {
    let (out, mut tt) = authored("retime-left");
    let _ = std::fs::remove_dir_all(&out);
    tt.set_on_track("B", false);
    let c = tt.add_trip("1", "C", Vec::new());
    let (ways, mut left) = tried(&tt);
    left.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!((ways.len(), ways[0].trip.as_str()), (1, "A"));
    assert_eq!(left, [("B".to_string(), Left::NoWay), (c, Left::NoStops)]);
}

/// A timetable of one line: trips of `n` stops numbered from the id given, and tours of (trip,
/// departure).
fn line(trips: &[(&str, &[i64], f32)], tours: &[&[(&str, f32)]]) -> Timetable {
    let mut tt = Timetable::default();
    tt.trips = trips.iter().map(|(n, s, m)| Trip { name: n.to_string(), stations: s.to_vec(), profiles: vec![profile(*m, &[])], ..Default::default() }).collect();
    let tours = tours.iter().enumerate().map(|(i, t)| omsi_timetable::Tour { number: (i + 1).to_string(), extra: "1023".into(), trips: t.iter().map(|(n, d)| omsi_timetable::TourTrip { trip: n.to_string(), profile: 0, departure: *d }).collect(), ..Default::default() }).collect();
    tt.lines.push(Line { name: "1".into(), tours, ..Default::default() });
    tt
}

#[test]
fn a_stop_to_wait_at_is_suggested_for_a_long_trip() {
    let ids: Vec<i64> = (0..11).collect();
    let tt = line(&[("L", &ids, 60.0), ("W", &ids, 60.0), ("S", &[0, 1, 2], 10.0)], &[]);
    let way = |t: &str, leg: f64, n: usize| retime::Way { trip: t.into(), km: 20.0, raw: Estimate { legs: vec![leg; n - 1], ..Default::default() } };
    let row = |tt: &Timetable, w: &retime::Way, chosen, room: &dyn Fn(i64) -> Room, calls: &HashMap<i64, usize>| retime::row(tt, w, &Trial::default(), chosen, room, calls).unwrap();
    let wide = |_: i64| Room { length: 30.0, hub: false };
    let none = HashMap::new();
    let long = way("L", 400.0, 11);
    let r = row(&tt, &long, None, &wide, &none);
    assert!(r.early() > 6.0);
    assert!(matches!(r.wait, Some(5 | 6)), "nearest 55 %: {:?}", r.wait);
    // a stop too short or too busy is passed over, an interchange goes first however busy
    let at = r.wait.unwrap() as i64;
    let short = |id: i64| Room { length: if id == at { 12.0 } else { 30.0 }, hub: false };
    assert!(row(&tt, &long, None, &short, &none).wait.is_some_and(|k| k as i64 != at));
    let busy: HashMap<i64, usize> = [(at, 300)].into();
    assert!(row(&tt, &long, None, &wide, &busy).wait.is_some_and(|k| k as i64 != at));
    let hub = |id: i64| Room { length: 30.0, hub: id == 8 };
    assert_eq!(row(&tt, &long, None, &hub, &[(8, 2000)].into()).wait, Some(8));
    // all too busy: the next limits
    let all: HashMap<i64, usize> = ids.iter().map(|i| (*i, 300)).collect();
    assert!(row(&tt, &long, None, &wide, &all).wait.is_some());
    // switched off, or another chosen; never where there is one, nor on a short trip
    assert_eq!([row(&tt, &long, Some(None), &wide, &none).wait, row(&tt, &long, Some(Some(3)), &wide, &none).wait], [None, Some(3)]);
    assert_eq!(row(&tt, &way("S", 200.0, 3), None, &wide, &none).wait, None);
    let mut has = tt.clone();
    has.trip_mut("L").unwrap().profiles[0].other_stopping = vec![(2, 4)];
    let r = row(&has, &long, None, &wide, &none);
    assert!(r.waits_already && r.wait.is_none() && r.profiles[0].other_stopping == [(2, 4)]);
}

#[test]
fn late_departures_and_buses_are_counted() {
    // out and back between 1 and 2, every 20 minutes, 30 minutes a trip
    let tours: Vec<Vec<(&str, f32)>> = (0..4).map(|k| vec![("O", 600.0 + 20.0 * k as f32), ("R", 640.0 + 20.0 * k as f32)]).collect();
    let tours: Vec<&[(&str, f32)]> = tours.iter().map(|t| t.as_slice()).collect();
    let tt = line(&[("O", &[1, 2], 30.0), ("R", &[2, 1], 30.0)], &tours);
    let same = |_: &str, _: usize| None;
    assert!(retime::late(&tt, &same).is_empty());
    let longer = |t: &str, _: usize| (t == "O").then_some(42.0);
    let l = retime::late(&tt, &longer);
    assert_eq!((l.len(), l[0].tour.as_str(), l[0].next.as_str(), l[0].minutes), (4, "1", "R", 2.0));
    let (ai, at) = (|_: &str| None, |_: i64| None);
    // O 10:00 is there at 10:30, ready 10:35, takes R 10:40, back 11:10: four out at 11:00
    assert_eq!(retime::buses(&tt, &tt.lines[0], &same, &ai, &at), [4; 7]);
    // ten minutes a trip: three, one of them standing at the end between two trips
    let quick = |_: &str, _: usize| Some(10.0);
    assert_eq!(retime::buses(&tt, &tt.lines[0], &quick, &ai, &at)[0], 3);
}

/// The trips of the real map (`OPENMAPPER_WAY_MAPS`, its `now`), nothing written.
#[test]
#[ignore]
fn the_real_map_tried() {
    let Some(dir) = std::env::var_os("OPENMAPPER_WAY_MAPS").map(std::path::PathBuf::from) else { return };
    let _one = crate::doc::one_map();
    let omsi = super::tests::omsi_root().unwrap();
    let roots = crate::install::Roots { content: omsi.clone(), omsi: omsi.clone() };
    let doc = crate::doc::Document::load_in_place(&roots, &dir.join("now").join("global.cfg")).unwrap();
    let net = Network::build(&doc, &mut Files::new(vec![omsi]));
    let tt = &doc.timetable;
    let at: HashMap<i64, glam::DVec3> = net.stops.iter().map(|s| (s.1, s.2)).collect();
    let t0 = std::time::Instant::now();
    let (mut ways, mut left) = (Vec::new(), Vec::new());
    for t in &tt.trips {
        let pos: Vec<_> = t.stations.iter().map(|id| at.get(id).copied()).collect();
        match retime::way(&net, tt, &t.name, &Driving::default(), || way::of_trip(&net, tt, &t.name, &doc.order, &pos, doc.global.left_hand_traffic)) {
            Ok(w) => ways.push(w),
            Err(l) => left.push((t.name.clone(), l)),
        }
    }
    eprintln!("{} trips reckoned in {:.1} s, {} left out: {left:?}", ways.len(), t0.elapsed().as_secs_f64(), left.len());
    let trial = Trial::default();
    let calls = retime::calls_a_day(tt);
    let room = |_: i64| Room { length: 30.0, hub: false };
    let t0 = std::time::Instant::now();
    let rows: Vec<_> = ways.iter().filter_map(|w| retime::row(tt, w, &trial, None, &room, &calls)).collect();
    eprintln!("table {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);
    // the worked trips: the riders known, and 2.5 for all
    for t in check_values() {
        let Some(w) = ways.iter().find(|w| w.trip == t[0].0) else { eprintln!("{}: not there", t[0].0); continue };
        let legs: Vec<f64> = t[1..].iter().map(|r| r.2).collect();
        let off = if legs.len() == w.raw.legs.len() { legs.iter().zip(&w.raw.legs).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max) } else { f64::NAN };
        let calls: Vec<bool> = t.iter().map(|r| r.1).collect();
        let riders: Vec<f64> = t.iter().map(|r| r.3).collect();
        let (mut b, mut flat) = (w.raw.clone(), w.raw.clone());
        b.stand(&calls, &trial.driving, Some(&riders));
        flat.stand(&calls, &trial.driving, None);
        let mut old = w.raw.clone();
        old.stand(&calls, &Driving::before(), None);
        let m = |e: &Estimate, p: f64| e.paced(p).total() / 60.0;
        eprintln!("{}: before {:.1}, new {:.1} you {:.1} AI {:.1} (2.5 riders: {:.1}); in the map {:.1}; legs differ at most {off:.1} s", w.trip, m(&old, 1.0), m(&b, 0.76), m(&b, trial.you), m(&b, trial.ai), m(&flat, 0.76), rows.iter().find(|r| r.trip == w.trip).map_or(0.0, |r| r.now_total()));
    }
    let mut d: Vec<(f64, &str, f64, f64)> = rows.iter().map(|r| (r.new_total() - r.now_total(), r.trip.as_str(), r.now_total(), r.new_total())).collect();
    for m in [0.5, 1.0, 2.0, 3.0, 5.0] {
        eprintln!("within {m} min: {} of {}", d.iter().filter(|x| x.0.abs() <= m + 0.01).count(), d.len());
    }
    d.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    eprintln!("farthest off: {:?}", d.iter().take(25).collect::<Vec<_>>());
    eprintln!("a timed stop suggested for {}, {} have one", rows.iter().filter(|r| r.wait.is_some()).count(), rows.iter().filter(|r| r.waits_already).count());
    let used: HashMap<String, f64> = rows.iter().map(|r| (r.trip.to_lowercase(), r.new_total())).collect();
    let late = retime::late(tt, &|t, k| rows.iter().find(|r| r.trip.eq_ignore_ascii_case(t)).and_then(|r| r.profiles.get(k)).map(|p| p.factor as f64));
    eprintln!("{} departures late: {:?}", late.len(), late.iter().take(5).collect::<Vec<_>>());
    let t0 = std::time::Instant::now();
    let (mut now, mut new) = (0, 0);
    for l in &tt.lines {
        let ai = |_: &str| None;
        let at = |id: i64| at.get(&id).copied();
        now += retime::buses(tt, l, &|_, _| None, &ai, &at).iter().max().unwrap();
        new += retime::buses(tt, l, &|t, _| used.get(&t.to_lowercase()).copied(), &ai, &at).iter().max().unwrap();
    }
    eprintln!("buses over all lines: {now} now, {new} then ({:.0} ms)", t0.elapsed().as_secs_f64() * 1000.0);
    assert!(rows.len() > 300);
}
