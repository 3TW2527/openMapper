use glam::DVec3;

use super::network::{Files, Network, PathKey};
use super::*;

pub(crate) fn omsi_root() -> Option<std::path::PathBuf> {
    let r = crate::install::find_omsi_root(&crate::install::Prefs::default());
    if r.is_none() {
        eprintln!("no OMSI 2 installation: skipped");
    }
    r
}

/// The map's grid is global (`omsi_map::configure_grid`): one map at a time, for every
/// test of the crate that reads or makes one.
pub(crate) fn one_map() -> crate::doc::OneMap {
    crate::doc::one_map()
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("openmapper-tt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("TTData")).unwrap();
    d
}

/// Everything written as it was read, read again with openOMSI's reader.
fn write_all(tt: &Timetable, dir: &Path) {
    let d = dir.join("TTData");
    std::fs::write(d.join("Busstops.cfg"), encode(&busstops_text(&tt.stops))).unwrap();
    std::fs::write(d.join("StnLinks.cfg"), encode(&stnlinks_text(&tt.links, &tt.stops))).unwrap();
    for t in &tt.trips {
        std::fs::write(d.join(format!("{}.ttp", t.name)), encode(&placed::trip_file(tt, t))).unwrap();
    }
    for t in &tt.tracks {
        std::fs::write(d.join(format!("{}.ttr", track_name(t))), encode(&track_text(t))).unwrap();
    }
    for l in &tt.lines {
        std::fs::write(d.join(format!("{}.ttl", l.name)), encode(&line_text(l))).unwrap();
    }
}

fn same(a: &TimetableData, b: &TimetableData, what: &str) {
    assert_eq!(a.bus_stops, b.bus_stops, "{what}: stops");
    assert_eq!(a.stn_links.len(), b.stn_links.len(), "{what}: links");
    for (x, y) in a.stn_links.iter().zip(&b.stn_links) {
        assert_eq!((x.from_id, x.to_id, x.params, &x.entries), (y.from_id, y.to_id, y.params, &y.entries), "{what}: link");
        assert!((x.length - y.length).abs() < 1e-6);
    }
    assert_eq!(a.trips.len(), b.trips.len(), "{what}: trips");
    for (x, y) in a.trips.iter().zip(&b.trips) {
        assert_eq!((&x.name, &x.display_name, &x.terminus, &x.line, x.train_reverse), (&y.name, &y.display_name, &y.terminus, &y.line, y.train_reverse), "{what}: trip");
        assert_eq!((&x.stations, &x.stations_legacy, &x.profiles), (&y.stations, &y.stations_legacy, &y.profiles), "{what}: trip {}", x.name);
    }
    assert_eq!(a.tracks.len(), b.tracks.len(), "{what}: tracks");
    for (x, y) in a.tracks.iter().zip(&b.tracks) {
        assert_eq!(x.entries, y.entries, "{what}: track {}", track_name(x));
    }
    assert_eq!(a.lines.len(), b.lines.len(), "{what}: lines");
    for (x, y) in a.lines.iter().zip(&b.lines) {
        assert_eq!((&x.name, x.user_allowed, x.priority, &x.tours), (&y.name, y.user_allowed, y.priority, &y.tours), "{what}: line");
    }
}

#[test]
fn stock_timetables_round_trip() {
    let Some(root) = omsi_root() else { return };
    for m in ["Grundorf", "Berlin-Spandau"] {
        let src = root.join("maps").join(m);
        if !src.join("TTData").is_dir() {
            continue;
        }
        let tt = Timetable::load(&src, &[]);
        assert!(!tt.lines.is_empty(), "{m}: lines");
        let out = scratch(m);
        write_all(&tt, &out);
        let back = TimetableData::load(&out);
        assert!(back.errors.is_empty(), "{:?}", back.errors);
        same(&TimetableData::load(&src), &back, m);
        eprintln!("{m}: {} lines, {} trips, {} tracks, {} links, {} stops read back the same", tt.lines.len(), tt.trips.len(), tt.tracks.len(), tt.links.len(), tt.stops.len());
        let _ = std::fs::remove_dir_all(&out);
    }
}

#[test]
fn only_what_changed_is_written() {
    let mut tt = Timetable::default();
    let out = scratch("changed");
    let line = tt.add_line("7");
    let trip = tt.add_trip(&line, "7_A-B", vec![11, 12]);
    tt.lines[0].tours.push(omsi_timetable::Tour { number: "1".into(), ai_group: "Busses".into(), extra: ALL_DAYS.to_string(), trips: vec![omsi_timetable::TourTrip { trip: trip.clone(), profile: 0, departure: 6.0 * 60.0 }] });
    save_to(&mut tt, &out, &[]).unwrap();
    let back = TimetableData::load(&out);
    assert_eq!(back.lines.len(), 1);
    assert_eq!(back.lines[0].tours[0].trips[0].trip, "7_A-B");
    assert_eq!(back.trips[0].stations, vec![11, 12]);
    assert!(!tt.dirty);
    // a rename takes the old files away
    tt.rename_trip("7_A-B", "7_B-A").unwrap();
    tt.rename_line("7", "8").unwrap();
    save_to(&mut tt, &out, &[]).unwrap();
    let back = TimetableData::load(&out);
    assert_eq!(back.trips.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), vec!["7_B-A"]);
    assert_eq!(back.lines.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), vec!["8"]);
    assert_eq!(back.lines[0].tours[0].trips[0].trip, "7_B-A");
    assert_eq!(back.trips[0].line, "8");
    tt.delete_line("8");
    save_to(&mut tt, &out, &[]).unwrap();
    let back = TimetableData::load(&out);
    assert!(back.lines.is_empty() && back.trips.is_empty());
    let _ = std::fs::remove_dir_all(&out);
}

/// A tour without a depot (a new map's ailists.cfg has none) keeps its days.
#[test]
fn a_tour_without_depot_reads_back() {
    let mut tt = Timetable::default();
    let line = tt.add_line("3");
    tt.lines[0].tours.push(omsi_timetable::Tour { number: "1".into(), ai_group: String::new(), extra: "799".into(), trips: vec![omsi_timetable::TourTrip { trip: "3_A".into(), profile: 0, departure: 400.0 }] });
    let back = omsi_timetable::Line::parse(&omsi_cfg::CfgFile::from_str(format!("{line}.ttl"), &line_text(&tt.lines[0])));
    assert_eq!(back.tours, tt.lines[0].tours);
}

#[test]
fn text_that_1252_cannot_hold_is_utf16() {
    assert_eq!(encode("Bf. Zoo\n"), b"Bf. Zoo\r\n".to_vec());
    assert_eq!(encode("Straße"), vec![b'S', b't', b'r', b'a', 0xDF, b'e']);
    let b = encode("Вокзал");
    assert_eq!(&b[..2], &[0xFF, 0xFE]);
    assert_eq!(omsi_cfg::decode_text(&b), "Вокзал");
}

#[test]
fn lengths_as_omsi_writes_them() {
    assert_eq!(route::sig3(19.853), 19.9);
    assert_eq!(route::sig3(271.6), 272.0);
    assert_eq!(route::sig3(2.2834), 2.28);
    assert_eq!(route::sig3(0.0), 0.0);
}

/// The times at the stops follow the distance between the fixed ones.
#[test]
fn stop_times_spread_by_distance() {
    let mut p = omsi_timetable::TripProfile { name: "standard".into(), factor: 8.0, ..Default::default() };
    let t = stop_times(3, &[100.0, 300.0], &p);
    assert_eq!(t.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(), vec![(0.0, 0.0), (2.0, 2.0), (8.0, 8.0)]);
    set_stop_time(&mut p, 4, 1, Some(5.0));
    let t = stop_times(4, &[100.0, 100.0, 100.0], &p);
    assert_eq!(t.iter().map(|x| x.1).collect::<Vec<_>>(), vec![0.0, 5.0, 6.5, 8.0]);
    assert!(t[1].2 && !t[2].2);
    assert_eq!(p.man_dep_time, vec![(1, 5.0)]);
    set_stop_time(&mut p, 4, 3, Some(9.0));
    assert_eq!(p.man_arr_time, vec![(3, 9.0)]);
    set_stop_time(&mut p, 4, 1, None);
    assert!(p.man_dep_time.is_empty());
}

/// Holidays.txt written and read back the same through openOMSI's reader; Grundorf's too.
#[test]
fn holidays_round_trip() {
    let c = omsi_map::Calendar {
        ranges: vec![omsi_map::HolidayRange { start: 20260720, end: 20260830, name: "Summer".into() }],
        holidays: vec![omsi_map::Holiday { date: 20261225, name: "Christmas".into() }, omsi_map::Holiday { date: 20270101, name: "New Year".into() }],
    };
    let back = omsi_map::Calendar::parse(&omsi_cfg::CfgFile::from_str("Holidays.txt", &holidays_text(&c)));
    assert_eq!(back, c);
    if let Some(root) = omsi_root() {
        let p = root.join("maps").join("Grundorf").join("Holidays.txt");
        if let Ok(g) = omsi_map::Calendar::load(&p) {
            let mut sorted = g.clone();
            sorted.ranges.sort_by_key(|r| r.start);
            sorted.holidays.sort_by_key(|h| h.date);
            let mut again = omsi_map::Calendar::parse(&omsi_cfg::CfgFile::from_str("Holidays.txt", &holidays_text(&g)));
            again.ranges.sort_by_key(|r| r.start);
            again.holidays.sort_by_key(|h| h.date);
            assert_eq!(again, sorted);
            assert!(g.holidays.len() > 50);
        }
    }
}

#[test]
fn clock_times() {
    assert_eq!(clock(247.0), "4:07");
    assert_eq!(clock(24.0 * 60.0 + 10.0), "24:10");
}

/// Grundorf's network as openMapper reads it names the paths of the stock tracks with
/// the same numbers OMSI wrote, and the route found through line 76's stops runs where the
/// stock one does.
#[test]
fn grundorf_routes_like_omsi() {
    let Some(root) = omsi_root() else { return };
    let cfg = root.join("maps").join("Grundorf").join("global.cfg");
    if !cfg.is_file() {
        return;
    }
    let _map = one_map();
    let roots = crate::install::Roots::new(root.clone());
    let doc = Document::load(&roots, &cfg, |_| {}).unwrap();
    let mut files = Files::new(vec![root.clone()]);
    let net = Network::build(&doc, &mut files);
    assert!(net.lanes.len() > 100, "{} lanes", net.lanes.len());
    let tt = &doc.timetable;
    for trip in ["76_BH-Kk", "76_Kk-BH"] {
        let track = tt.track(trip).unwrap();
        let mut hit = 0;
        for e in &track.entries {
            let v = &e.values;
            let key = PathKey { tile: doc.order[v[2] as usize], id: v[0] as i64, path: v[1] as usize };
            let Some(l) = net.by_key.get(&key).and_then(|l| l.first()) else { continue };
            let l = &net.lanes[*l];
            assert_eq!(l.internal as f64, v[3], "{trip}: internal number of {key:?}");
            assert!((route::sig3(l.file_length) - v[4]).abs() < 1e-9, "{trip}: length of {key:?}: {} vs {}", l.file_length, v[4]);
            hit += 1;
        }
        assert!(hit * 10 >= track.entries.len() * 9, "{trip}: {hit} of {} entries on the network", track.entries.len());
        // the route through the trip's stops
        let t = tt.trip(trip).unwrap();
        let pos: Vec<Option<DVec3>> = t.stations.iter().map(|id| stop_world(&doc, &mut files, *id)).collect();
        let r = route::find(&net, &pos, doc.global.left_hand_traffic, None);
        assert!(r.ok(), "{trip}: {:?}", r.problems);
        let ours: Vec<(f64, f64, f64)> = r.track(&net, &doc.order).iter().map(|e| (e.values[0], e.values[1], e.values[2])).collect();
        let stock: Vec<(f64, f64, f64)> = track.entries.iter().map(|e| (e.values[0], e.values[1], e.values[2])).collect();
        let common = ours.iter().filter(|k| stock.contains(k)).count();
        eprintln!("{trip}: {} lanes found, {} in the stock track of {}, {:.0} m", ours.len(), common, stock.len(), r.length());
        assert!(common * 10 >= ours.len() * 8, "{trip}: ours {ours:?}\nstock {stock:?}");
        // the station links' lengths as OMSI measured them
        let links = r.links(&net, &doc.order, &t.stations);
        for l in &links {
            if let Some(s) = tt.links.iter().find(|x| x.from_id == l.from_id && x.to_id == l.to_id) {
                eprintln!("  {} -> {}: {:.1} m (OMSI {:.1} m)", l.from_id, l.to_id, l.length, s.length);
                assert!((l.length - s.length).abs() < s.length * 0.15 + 15.0, "link {} -> {}: {} vs {}", l.from_id, l.to_id, l.length, s.length);
            }
        }
    }
}


/// A line made the way the Lines window makes one, on Grundorf: its stops routed, saved
/// next to the stock files and read back by openOMSI's reader, its track where line 76's runs.
#[test]
fn a_new_line_on_grundorf_saves_and_reads_back() {
    let Some(root) = omsi_root() else { return };
    let cfg = root.join("maps").join("Grundorf").join("global.cfg");
    if !cfg.is_file() {
        return;
    }
    let _map = one_map();
    let roots = crate::install::Roots::new(root.clone());
    let doc = Document::load(&roots, &cfg, |_| {}).unwrap();
    let mut files = Files::new(vec![root.clone()]);
    let net = Network::build(&doc, &mut files);
    let mut tt = doc.timetable.clone();
    let out = scratch("newline");
    // the stock files first, as a save of an installation map copies them
    write_all(&tt, &out);
    let stops = vec![108, 104, 129, 763];
    let line = tt.add_line("99");
    let trip = tt.add_trip(&line, "99_test", stops.clone());
    let pos: Vec<Option<DVec3>> = stops.iter().map(|id| stop_world(&doc, &mut files, *id)).collect();
    let r = route::find(&net, &pos, false, None);
    assert!(r.ok(), "{:?}", r.problems);
    tt.set_route(&trip, r.track(&net, &doc.order), r.links(&net, &doc.order, &stops), r.placed());
    tt.lines.iter_mut().find(|l| l.name == line).unwrap().tours.push(omsi_timetable::Tour {
        number: "1".into(),
        ai_group: "Busses".into(),
        extra: ALL_DAYS.to_string(),
        trips: vec![omsi_timetable::TourTrip { trip: trip.clone(), profile: 0, departure: 8.0 * 60.0 }],
    });
    let ids: Vec<(TileKey, i64)> = net.stops.iter().map(|s| (s.0, s.1)).collect();
    tt.sync_stops(stop_entries(&doc, &ids));
    save_to(&mut tt, &out, &doc.order).unwrap();
    let back = TimetableData::load(&out);
    assert!(back.errors.is_empty(), "{:?}", back.errors);
    // the stock line is still there, the new one beside it
    assert!(back.lines.iter().any(|l| l.name == "76"));
    let l = back.lines.iter().find(|l| l.name == "99").unwrap();
    assert_eq!(l.tours[0].trips[0].trip, "99_test");
    // of OMSI's type 1: its stops on the track it names, in order
    let t = back.trip("99_test").unwrap();
    assert_eq!((t.display_name.as_str(), t.stations.len()), ("99_test", 0));
    assert_eq!(t.stations_legacy.iter().map(|r| r[0].parse::<i64>().unwrap()).collect::<Vec<_>>(), stops);
    let nums = |i: usize| t.stations_legacy.iter().map(|r| r[i].parse::<f64>().unwrap()).collect::<Vec<_>>();
    let own = back.tracks.iter().find(|t| track_name(t) == "99_test").unwrap();
    assert!(nums(1).windows(2).all(|w| w[0] <= w[1]) && nums(5).windows(2).all(|w| w[0] < w[1]), "{:?}", t.stations_legacy);
    assert!(nums(1).iter().zip(nums(6)).all(|(e, along)| along <= own.entries[*e as usize].values[4] + 0.1), "{:?}", t.stations_legacy);
    // (and its stops can be changed when the map is opened again)
    assert_eq!(Timetable::load(&out, &doc.order).trip("99_test").unwrap().stations, stops);
    // openOMSI drives a trip by the track named like it: the stock line's first lanes
    let track = back.tracks.iter().find(|t| track_name(t) == "99_test").unwrap();
    let stock = back.tracks.iter().find(|t| track_name(t) == "76_BH-Kk").unwrap();
    let key = |e: &TrackEntry| (e.values[0], e.values[1], e.values[2], e.values[3]);
    let n = track.entries.len();
    assert!(n > 5);
    assert_eq!(track.entries.iter().map(key).collect::<Vec<_>>(), stock.entries[..n].iter().map(key).collect::<Vec<_>>());
    // and OMSI 2 by the station links
    for w in stops.windows(2) {
        assert!(back.stn_links.iter().any(|x| x.from_id == w[0] && x.to_id == w[1]), "link {w:?}");
    }
    assert!(back.bus_stops.iter().any(|s| s.object_id == 763 && s.name == "Elsterplatz"));
    let _ = std::fs::remove_dir_all(&out);
}

/// On a map made in openMapper: a straight two-lane road of two linked splines with a stop
/// on either side; the bus keeps right, so the way runs north past the east stops and south
/// past the west ones.
#[test]
fn a_new_map_routes_on_the_right() {
    let Some(root) = omsi_root() else { return };
    let road = "Splines\\Marcel\\str_2spur_8m_sedan1.sli";
    let mut files = Files::new(vec![root.clone()]);
    if files.get(road).is_none() {
        return;
    }
    let _map = one_map();
    let roots = crate::install::Roots::new(root.clone());
    let mut doc = Document::new_map(&roots, "tt-test", "tt-test", 1);
    let k = (0, 0);
    let t = &mut doc.tiles.get_mut(&k).unwrap().tile;
    let spline = |id: i64, y: f64, prev: i64, next: i64| omsi_map::MapSpline { file: road.into(), id, prev_id: prev, next_id: next, pos: [150.0, y, 0.0], heading: 0.0, length: 50.0, ..Default::default() };
    t.splines.push(spline(1, 50.0, 0, 2));
    t.splines.push(spline(2, 100.0, 1, 0));
    let stop = |id: i64, x: f64, y: f64, name: &str| omsi_map::MapObject { file: "Sceneryobjects\\Generic\\bus_stop.sco".into(), id, pos: [x, y, 0.0], flag: 7, extra: vec![name.into(), "0".into(), "0".into(), "10".into()], ..Default::default() };
    t.objects.push(stop(10, 156.0, 60.0, "South East"));
    t.objects.push(stop(11, 156.0, 140.0, "North East"));
    t.objects.push(stop(12, 144.0, 140.0, "North West"));
    t.objects.push(stop(13, 144.0, 60.0, "South West"));
    let net = Network::build(&doc, &mut files);
    assert_eq!(net.stops.len(), 4);
    let pos = |ids: &[i64], files: &mut Files| ids.iter().map(|id| stop_world(&doc, files, *id)).collect::<Vec<_>>();
    let north = route::find(&net, &pos(&[10, 11], &mut files), false, None);
    assert!(north.ok(), "{:?}", north.problems);
    let lanes: Vec<(i64, usize)> = north.lanes.iter().map(|l| (net.lanes[*l].key.id, net.lanes[*l].key.path)).collect();
    assert_eq!(lanes, vec![(1, 2), (2, 2)]);
    assert!((north.length() - 80.0).abs() < 1.0, "{}", north.length());
    let south = route::find(&net, &pos(&[12, 13], &mut files), false, None);
    assert!(south.ok(), "{:?}", south.problems);
    let lanes: Vec<(i64, usize)> = south.lanes.iter().map(|l| (net.lanes[*l].key.id, net.lanes[*l].key.path)).collect();
    assert_eq!(lanes, vec![(2, 1), (1, 1)]);
    // a stop off any road
    let mut far = pos(&[10, 11], &mut files);
    far.push(Some(DVec3::new(10.0, 10.0, 0.0)));
    assert_eq!(route::find(&net, &far, false, None).problems, vec![route::Problem::NoRoad(2)]);
    // the track names tile index 0 and OMSI's numbers of the paths: four a spline
    let tr = north.track(&net, &doc.order);
    assert_eq!(tr[0].values, vec![1.0, 2.0, 0.0, 2.0, 50.0, 0.0]);
    assert_eq!(tr[1].values, vec![2.0, 2.0, 0.0, 6.0, 50.0, 0.0]);
    let links = north.links(&net, &doc.order, &[10, 11]);
    assert_eq!(links.len(), 1);
    assert_eq!((links[0].length, links[0].params[2], links[0].params[3]), (80.0, 10.0, 40.0));
    // the trip as saved: OMSI's type 1, its stops on the track named like it. They stand on
    // the right; the distance leaves the path before the stop's out, as OMSI 2's editor has it
    let ids: Vec<(TileKey, i64)> = net.stops.iter().map(|s| (s.0, s.1)).collect();
    let mut tt = Timetable::default();
    tt.sync_stops(stop_entries(&doc, &ids));
    let trip = tt.add_trip("1", "1_N", vec![10, 11]);
    tt.set_route(&trip, tr, links, north.placed());
    let out = scratch("typ1");
    save_to(&mut tt, &out, &doc.order).unwrap();
    let t = omsi_timetable::Trip::load(&out.join("TTData").join("1_N.ttp")).unwrap();
    assert_eq!((t.display_name.as_str(), t.terminus.as_str(), t.stations.len()), ("1_N", "North East", 0));
    let off = north.stops[0].1.off;
    assert!(north.stops.iter().all(|s| s.1.right) && off > 1.0);
    let row = |id: i64, entry: usize, name: &str, at: f64| vec![id.to_string(), entry.to_string(), name.to_string(), "0".into(), format!("{off:.3}"), format!("{at:.3}"), format!("{at:.3}"), "10.000".to_string()];
    assert_eq!(t.stations_legacy, vec![row(10, 0, "South East", 10.0), row(11, 1, "North East", 40.0)]);
    // on the other side of the road they are to the left
    let left = route::find(&net, &pos(&[13, 12], &mut files), true, None);
    assert!(left.ok() && left.placed().iter().all(|p| p.off < 0.0), "{:?}", left.placed());
    let _ = std::fs::remove_dir_all(&out);
}

/// A trip made here is saved with its stops on its track (type 1) and can still be changed
/// when read again, and so can one another program placed; one of station links (type 2) stays
/// so.
#[test]
fn new_trips_are_type_1_and_others_stay_as_they_are() {
    let out = scratch("types");
    let dir = out.join("TTData");
    let read = |n: &str| omsi_timetable::Trip::load(&dir.join(format!("{n}.ttp"))).unwrap();
    let typ2 = "[trip]\n\nOld\n7\n\n[station_typ2]\n1\n\n[station_typ2]\n2\n\n[profile]\nstandard\n5.000\n";
    let typ1 = "Created with Omsi\n\n[trip]\nstock\nOld\n7\n\n[station]\n1\n0\nA\n0\n-1.500\n5.000\n5.000\n0.000\n\n[profile]\nstandard\n5.000\n";
    std::fs::write(dir.join("old.ttp"), typ2).unwrap();
    std::fs::write(dir.join("stock.ttp"), typ1).unwrap();
    let order = [(0, 0), (1, 0), (2, 0)];
    let mut tt = Timetable::load(&out, &order);
    for (id, name, tile) in [(1, "A", 0), (2, "B", 2), (3, "C", 2)] {
        tt.stops.push(BusStopEntry { name: name.into(), group: tile, object_id: id, params: [60.0, 0.0, 0.0] });
    }
    tt.touch_stops();
    tt.trip_mut("old").unwrap().terminus = "New".into();
    tt.trip_mut("stock").unwrap().terminus = "New".into();
    tt.touch_trip("old");
    tt.touch_trip("stock");
    let new = tt.add_trip("7", "new", vec![1, 2]);
    // no way found yet: its stops are kept all the same
    save_to(&mut tt, &out, &order).unwrap();
    assert_eq!((read("new").stations, read("new").stations_legacy.len()), (vec![1, 2], 0));
    // (read again it is still one made here: its way found, it is of type 1)
    let mut tt = Timetable::load(&out, &order);
    let entry = |id: f64, tile: f64, len: f64| TrackEntry { values: vec![id, 0.0, tile, 0.0, len, 0.0] };
    let track = vec![entry(20.0, 0.0, 30.0), entry(21.0, 2.0, 40.0), entry(22.0, 2.0, 50.0)];
    let at = |entry: usize, along: f64| placed::Placed { entry, off: -1.5, along };
    // (the last stop at the start of the path after the first's: never before the first)
    tt.set_route(&new, track.clone(), Vec::new(), vec![at(0, 25.0), at(1, 4.0)]);
    save_to(&mut tt, &out, &order).unwrap();
    let row = |t: &omsi_timetable::Trip, i: usize| t.stations_legacy[i].join("|");
    let t = read("new");
    assert_eq!((t.display_name.as_str(), t.stations.len(), t.stations_legacy.len()), ("new", 0, 2));
    assert_eq!((row(&t, 0), row(&t, 1)), ("1|0|A|0|-1.500|25.000|25.000|60.000".into(), "2|1|B|2|-1.500|34.000|4.000|60.000".into()));
    // the others: only what was changed
    assert_eq!((read("old").stations, read("old").terminus, read("old").display_name), (vec![1, 2], "New".into(), String::new()));
    let s = read("stock");
    assert_eq!((s.display_name.as_str(), s.terminus.as_str(), row(&s, 0)), ("stock", "New", "1|0|A|0|-1.500|5.000|5.000|0.000".into()));
    let mut tt = Timetable::load(&out, &order);
    assert_eq!(tt.trip("stock").unwrap().stations, vec![1], "placed by another program: can be changed too");
    assert_eq!(tt.trip("new").unwrap().stations, vec![1, 2], "its stops can be changed");
    // renamed, a tile taken away and a stop renamed: the rows follow, the track's name too
    tt.rename_trip("new", "newer").unwrap();
    tt.stops.iter_mut().find(|s| s.object_id == 2).unwrap().name = "Bee".into();
    tt.touch_stops();
    save_to(&mut tt, &out, &[(0, 0), (2, 0)]).unwrap();
    assert!(!dir.join("new.ttp").exists());
    let t = read("newer");
    assert_eq!((t.display_name.as_str(), row(&t, 1)), ("newer", "2|1|Bee|1|-1.500|34.000|4.000|60.000".into()));
    // its stops changed and no way found: never the old places under the new stops
    tt.trip_mut("newer").unwrap().stations = vec![1, 3];
    tt.touch_route("newer");
    save_to(&mut tt, &out, &[(0, 0), (2, 0)]).unwrap();
    assert_eq!((read("newer").stations, read("newer").stations_legacy.len()), (vec![1, 3], 0));
    // found: two paths on, the one before the stop's left out of the distance
    tt.set_route("newer", track, Vec::new(), vec![at(0, 25.0), at(2, 9.0)]);
    let copy = { tt.add_line("7"); tt.duplicate_line("7").unwrap() };
    save_to(&mut tt, &out, &[(0, 0), (2, 0)]).unwrap();
    assert_eq!(row(&read("newer"), 1), "3|2|C|1|-1.500|39.000|9.000|60.000");
    let c = read(&format!("{copy}_newer"));
    assert_eq!((c.display_name, c.stations_legacy), (format!("{copy}_newer"), read("newer").stations_legacy));
    assert_eq!(read(&format!("{copy}_old")).stations, vec![1, 2], "a copy is of the kind it was copied from");
    let _ = std::fs::remove_dir_all(&out);
}

/// Berlin-Spandau's bus trips routed again: most find their way, about as long as OMSI's
/// own station links say.
#[test]
fn spandau_bus_trips_route() {
    let Some(root) = omsi_root() else { return };
    let cfg = root.join("maps").join("Berlin-Spandau").join("global.cfg");
    if !cfg.is_file() {
        return;
    }
    let _map = one_map();
    let roots = crate::install::Roots::new(root.clone());
    let doc = Document::load(&roots, &cfg, |_| {}).unwrap();
    let mut files = Files::new(vec![root.clone()]);
    let net = Network::build(&doc, &mut files);
    let tt = &doc.timetable;
    let (mut n, mut found, mut close) = (0, 0, 0);
    for t in tt.trips.iter().filter(|t| t.stations.len() >= 2) {
        n += 1;
        let pos: Vec<Option<DVec3>> = t.stations.iter().map(|id| stop_world(&doc, &mut files, *id)).collect();
        let r = route::find(&net, &pos, doc.global.left_hand_traffic, None);
        if !r.ok() {
            eprintln!("{}: {:?}", t.name, r.problems);
            continue;
        }
        found += 1;
        let stock: Option<f64> = t.stations.windows(2).map(|w| tt.links.iter().find(|l| l.from_id == w[0] && l.to_id == w[1]).map(|l| l.length)).sum();
        if let Some(s) = stock {
            if (r.length() - s).abs() < s * 0.1 + 50.0 {
                close += 1;
            } else {
                eprintln!("{}: {:.0} m, OMSI {:.0} m", t.name, r.length(), s);
            }
        }
    }
    eprintln!("Spandau: {found} of {n} bus trips routed, {close} within 10 % of OMSI's length");
    assert!(found * 10 >= n * 7, "{found} of {n}");
}

/// Undo and redo take the timetable back and forth; quick edits of one kind are one step,
/// and the files of what undo took away go on the next save.
#[test]
fn timetable_edits_undo_and_redo() {
    let Some(root) = omsi_root() else { return };
    let _map = one_map();
    let roots = crate::install::Roots::new(root.clone());
    let mut doc = Document::new_map(&roots, "tt-undo", "tt-undo", 1);
    let mut h = crate::history::History::default();
    let snap = |doc: &Document| crate::history::Snapshot { timetable: Some(doc.timetable.clone()), ..Default::default() };
    let before = snap(&doc);
    doc.timetable.add_line("5");
    h.push_snapshot("tt", before);
    // a second edit straight after: the same step
    let before = snap(&doc);
    doc.timetable.add_trip("5", "5_A", vec![1, 2]);
    h.push_snapshot("tt", before);
    assert!(h.can_undo());
    h.undo(&mut doc);
    assert!(doc.timetable.lines.is_empty() && doc.timetable.trips.is_empty());
    assert!(!h.can_undo());
    let out = scratch("undo");
    // what undo took away is not written; a file of it there before is taken away
    std::fs::write(out.join("TTData").join("5.ttl"), b"x").unwrap();
    save_to(&mut doc.timetable, &out, &[]).unwrap();
    assert!(!out.join("TTData").join("5.ttl").exists());
    h.redo(&mut doc);
    assert_eq!(doc.timetable.lines.len(), 1);
    assert_eq!(doc.timetable.trips[0].stations, vec![1, 2]);
    save_to(&mut doc.timetable, &out, &[]).unwrap();
    let back = TimetableData::load(&out);
    assert_eq!((back.lines.len(), back.trips.len()), (1, 1));
    let _ = std::fs::remove_dir_all(&out);
}

/// A tile taken away moves the ones after it up the `[map]` list: the stops' tile indices
/// follow on the next save, also when nothing of the timetable was edited.
#[test]
fn removing_a_tile_renumbers_an_unchanged_timetable() {
    let out = scratch("renumber");
    let mut tt = Timetable::default();
    tt.stops.push(BusStopEntry { name: "East".into(), group: 2, object_id: 5, params: [0.0; 3] });
    tt.touch_stops();
    save_to(&mut tt, &out, &[(0, 0), (1, 0), (2, 0)]).unwrap();
    assert!(!tt.dirty);
    save_to(&mut tt, &out, &[(0, 0), (2, 0)]).unwrap();
    let back = TimetableData::load(&out);
    assert_eq!(back.bus_stops[0].group, 1, "the stop's tile is now the second of the list");
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn a_line_copied_drives_copies_of_its_trips() {
    let mut tt = Timetable::default();
    let l = tt.add_line("76");
    let a = tt.add_trip(&l, "76_A-B", vec![1, 2]);
    let b = tt.add_trip(&l, "76_B-A", vec![2, 1]);
    tt.set_route(&a, vec![Default::default()], Vec::new(), Vec::new());
    let line = tt.lines.iter_mut().find(|x| x.name == l).unwrap();
    line.tours.push(omsi_timetable::Tour { number: "1".into(), trips: vec![omsi_timetable::TourTrip { trip: a.clone(), ..Default::default() }, omsi_timetable::TourTrip { trip: b.clone(), ..Default::default() }], ..Default::default() });
    let copy = tt.duplicate_line(&l).unwrap();
    assert_ne!(copy, l);
    let c = tt.lines.iter().find(|x| x.name == copy).unwrap();
    let driven: Vec<&str> = c.tours[0].trips.iter().map(|x| x.trip.as_str()).collect();
    assert_eq!(driven, vec![format!("{copy}_A-B"), format!("{copy}_B-A")]);
    assert_eq!(tt.trip(&format!("{copy}_A-B")).unwrap().stations, vec![1, 2]);
    assert_eq!(tt.trip(&format!("{copy}_A-B")).unwrap().line, copy);
    // (the way found for the first copied along; the second is found again)
    assert!(tt.track(&format!("{copy}_A-B")).is_some());
    // the original as it was
    assert_eq!(tt.lines.iter().find(|x| x.name == l).unwrap().tours[0].trips[0].trip, a);
    assert_eq!(tt.trips.len(), 4);
}

#[test]
fn the_stock_maps_trips_fit_their_roads_as_read() {
    let _map = crate::doc::one_map();
    let Some(omsi) = crate::install::find_omsi_root(&crate::install::Prefs::default()) else {
        eprintln!("no OMSI 2 installation: skipped");
        return;
    };
    let roots = crate::install::Roots { omsi: omsi.clone(), content: std::env::temp_dir().join(format!("openmapper-stale-{}", std::process::id())) };
    for name in ["Grundorf", "Berlin-Spandau"] {
        let cfg = omsi.join("maps").join(name).join("global.cfg");
        if !cfg.is_file() {
            continue;
        }
        let doc = crate::doc::Document::load(&roots, &cfg, |_| {}).unwrap();
        let mut files = Files::new(vec![roots.content.clone(), omsi.clone()]);
        let net = Network::build(&doc, &mut files);
        let on_map: std::collections::HashSet<i64> = doc.tiles.values().flat_map(|t| t.tile.splines.iter().map(|s| s.id).chain(t.tile.objects.iter().map(|o| o.id))).collect();
        let every: std::collections::HashSet<usize> = (0..doc.order.len()).collect();
        let stale = super::route::stale_trips(&doc.timetable, &net, &doc.order, &on_map, &every);
        eprintln!("{name}: {} of {} trips stale: {:?}", stale.len(), doc.timetable.trips.len(), stale.iter().take(5).collect::<Vec<_>>());
        // (Spandau lists tiles it does not ship: trips over them cannot fit)
        if name == "Grundorf" {
            assert!(stale.is_empty(), "{stale:?}");
        }
    }
}


/// A tram's stops stand at its track beside a road: its way is found on the track, a bus's
/// on the road; a track never runs on into a lane; a trip found on the tracks stays there.
#[test]
fn a_tram_trip_runs_on_its_track() {
    let tile = (0, 0);
    let mut net = Network::default();
    let north = |x: f64, y0: f64, y1: f64| vec![DVec3::new(x, y0, 0.0), DVec3::new(x, y1, 0.0)];
    // a road north in two pieces, and 8 m east of it a track north in two pieces; where the
    // first piece of track ends a car lane begins as well
    net.add(PathKey { tile, id: 1, path: 0 }, north(0.0, 0.0, 100.0), 100.0, 0, 0, (true, false));
    net.add(PathKey { tile, id: 2, path: 0 }, north(0.0, 100.0, 200.0), 100.0, 1, 0, (true, false));
    net.add(PathKey { tile, id: 3, path: 0 }, north(8.0, 0.0, 100.0), 100.0, 2, 0, (true, true));
    net.add(PathKey { tile, id: 4, path: 0 }, north(8.0, 100.0, 200.0), 100.0, 3, 0, (true, true));
    net.add(PathKey { tile, id: 5, path: 0 }, north(8.0, 100.0, 120.0), 20.0, 4, 0, (true, false));
    net.link();
    let first_track = net.by_key[&PathKey { tile, id: 3, path: 0 }][0];
    let ids: Vec<i64> = net.lanes[first_track].next.iter().map(|&l| net.lanes[l].key.id).collect();
    assert_eq!(ids, vec![4], "a track runs on into the track only");
    let at = |pts: &[(f64, f64)]| pts.iter().map(|p| Some(DVec3::new(p.0, p.1, 0.0))).collect::<Vec<_>>();
    let on = |r: &route::Route| r.lanes.iter().map(|l| net.lanes[*l].key.id).collect::<Vec<_>>();
    // the tram's stops, 3 m east of the track (and 11 m of the road)
    let tram = at(&[(11.0, 50.0), (11.0, 180.0)]);
    let r = route::find(&net, &tram, false, None);
    assert!(r.ok(), "{:?}", r.problems);
    assert_eq!((r.ways, on(&r)), (Some(route::Ways::Rail), vec![3, 4]));
    // a bus's stops at the kerb
    let bus = at(&[(2.5, 50.0), (2.5, 180.0)]);
    let r = route::find(&net, &bus, false, None);
    assert_eq!((r.ways, on(&r)), (Some(route::Ways::Road), vec![1, 2]));
    // a stop too far from the road for a bus: the tracks still serve it
    let r = route::find(&net, &at(&[(11.0, 50.0), (20.0, 180.0)]), false, None);
    assert_eq!((r.ways, on(&r)), (Some(route::Ways::Rail), vec![3, 4]));
    let r = route::find(&net, &at(&[(11.0, 50.0), (20.0, 180.0)]), false, Some(route::Ways::Road));
    assert_eq!(r.problems, vec![route::Problem::NoRoad(1)]);
    // set to the road, the tram's stops are driven past on it
    let r = route::find(&net, &tram, false, Some(route::Ways::Road));
    assert_eq!((r.ways, on(&r)), (Some(route::Ways::Road), vec![1, 2]));
    // a trip whose way was found on the tracks is found there again
    let r = route::find(&net, &tram, false, None);
    let mut tt = Timetable::default();
    let line = tt.add_line("5");
    let trip = tt.add_trip(&line, "5_1", vec![10, 11]);
    assert_eq!(route::ways_of(&tt, &trip, &net, &[tile]), None);
    tt.set_route(&trip, r.track(&net, &[tile]), r.links(&net, &[tile], &[10, 11]), r.placed());
    assert_eq!(route::ways_of(&tt, &trip, &net, &[tile]), Some(route::Ways::Rail));
}

/// A road object's lane that ends a couple of metres off the road it meets (laid a little
/// under it, as Städtedreieck's are) still runs on into the road, as openOMSI links them
/// (#120); a road on a bridge over it, 6 m up, does not.
#[test]
fn a_lane_a_little_off_the_road_in_height_runs_on_into_it() {
    let tile = (0, 0);
    let mut net = Network::default();
    let north = |y0: f64, y1: f64, z: f64| vec![DVec3::new(0.0, y0, z), DVec3::new(0.0, y1, z)];
    net.add(PathKey { tile, id: 1, path: 0 }, north(0.0, 20.0, -2.5), 20.0, 0, 0, (false, false));
    net.add(PathKey { tile, id: 2, path: 0 }, north(20.0, 120.0, 0.0), 100.0, 1, 0, (true, false));
    net.add(PathKey { tile, id: 3, path: 0 }, north(20.0, 120.0, 6.0), 100.0, 2, 0, (true, false));
    net.link();
    let first = net.by_key[&PathKey { tile, id: 1, path: 0 }][0];
    let ids: Vec<i64> = net.lanes[first].next.iter().map(|&l| net.lanes[l].key.id).collect();
    assert_eq!(ids, vec![2]);
}

/// A lane of a broken spline far out (Solnechnogorsk_2024 has some 10^22 m north) is linked
/// with the rest without the cell numbers overflowing: saving the map stopped there.
#[test]
fn a_lane_at_the_end_of_the_numbers_is_linked_without_overflowing() {
    let tile = (0, 0);
    let mut net = Network::default();
    let north = |y0: f64, y1: f64| vec![DVec3::new(0.0, y0, 0.0), DVec3::new(0.0, y1, 0.0)];
    net.add(PathKey { tile, id: 1, path: 0 }, north(1.15e22, 1.15e22 + 10.0), 10.0, 0, 0, (true, false));
    net.add(PathKey { tile, id: 2, path: 0 }, north(-1.15e22 - 10.0, -1.15e22), 10.0, 1, 0, (true, false));
    net.add(PathKey { tile, id: 3, path: 0 }, north(0.0, 20.0), 20.0, 2, 0, (true, false));
    net.link();
    assert!(net.lanes.iter().all(|l| l.next.is_empty()));
}

/// A road north: `A` to y 100, a 1 m piece `S` (a junction's connector), `B` on from y 101
/// to a junction at y 120 and a detour `D` beside it; on past the junction, and a road
/// leading into `A` from the south.
fn junction_net() -> (Network, std::collections::HashMap<i64, usize>) {
    let tile = (0, 0);
    let mut net = Network::default();
    let p = |pts: &[(f64, f64)]| pts.iter().map(|q| DVec3::new(q.0, q.1, 0.0)).collect::<Vec<_>>();
    // (one way each: direction 0, the way the points run)
    let mut add = |id: i64, pts: Vec<DVec3>, spline: bool| {
        let len: f64 = pts.windows(2).map(|w| (w[1] - w[0]).length()).sum();
        net.add(PathKey { tile, id, path: 0 }, pts, len, id as usize, 0, (spline, false));
    };
    add(1, p(&[(0.0, 0.0), (0.0, 100.0)]), true);
    add(2, p(&[(0.0, 100.0), (0.0, 101.0)]), false);
    add(3, p(&[(0.0, 101.0), (0.0, 120.0)]), true);
    add(4, p(&[(0.0, 101.0), (2.0, 106.0), (2.0, 115.0), (0.0, 120.0)]), false);
    add(5, p(&[(0.0, 120.0), (0.0, 220.0)]), true);
    add(6, p(&[(0.0, -100.0), (0.0, 0.0)]), true);
    net.link();
    let ids = (1..=6).map(|id| (id, net.by_key[&PathKey { tile, id, path: 0 }][0])).collect();
    (net, ids)
}

/// A short piece between two paths is driven, not jumped over to the path after it: the
/// way found joins all along, as the game's bus needs it to (#122).
#[test]
fn a_short_connector_is_driven_not_jumped() {
    let (net, id) = junction_net();
    // (path 3 starts 1 m past path 1's end, within the 1.5 m a link may span)
    assert_eq!(net.lanes[id[&1]].next, vec![id[&2]]);
    let at = |pts: &[(f64, f64)]| pts.iter().map(|p| Some(DVec3::new(p.0, p.1, 0.0))).collect::<Vec<_>>();
    let r = route::find(&net, &at(&[(2.5, 50.0), (2.5, 180.0)]), false, None);
    assert!(r.ok(), "{:?}", r.problems);
    let ids: Vec<i64> = r.lanes.iter().map(|l| net.lanes[*l].key.id).collect();
    assert_eq!(ids, vec![1, 2, 3, 5]);
    assert!(way::gaps(&net, &r.lanes).is_empty());
    // the track read back names the same lanes
    let track = r.track(&net, &[(0, 0)]);
    let back: Vec<Option<usize>> = way::lanes_of_track(&net, &track, &[(0, 0)]);
    assert_eq!(back, r.lanes.iter().map(|l| Some(*l)).collect::<Vec<_>>());
    // a way that leaves the piece out breaks where it is
    let broken = vec![id[&1], id[&3], id[&5]];
    let g = way::gaps(&net, &broken);
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].0, 0);
    assert!((g[0].1 - 1.0).abs() < 1e-6);
}

/// Two short pieces laid exactly on each other between two paths (a helper
/// street on a junction's own piece): neither is left out for the other,
/// the road goes on over them, and the path after them is still not jumped to.
#[test]
fn two_short_pieces_on_each_other_do_not_end_the_road() {
    let tile = (0, 0);
    let mut net = Network::default();
    let p = |pts: &[(f64, f64)]| pts.iter().map(|q| DVec3::new(q.0, q.1, 0.0)).collect::<Vec<_>>();
    let mut add = |id: i64, pts: Vec<DVec3>| net.add(PathKey { tile, id, path: 0 }, pts, 1.0, id as usize, 0, (true, false));
    add(1, p(&[(0.0, 0.0), (0.0, 100.0)]));
    add(2, p(&[(0.0, 100.0), (0.0, 101.0)]));
    add(3, p(&[(0.0, 100.0), (0.0, 101.0)]));
    add(4, p(&[(0.0, 101.0), (0.0, 200.0)]));
    net.link();
    let first = net.by_key[&PathKey { tile, id: 1, path: 0 }][0];
    let mut ids: Vec<i64> = net.lanes[first].next.iter().map(|&l| net.lanes[l].key.id).collect();
    ids.sort();
    assert_eq!(ids, vec![2, 3]);
    let r = route::find(&net, &[Some(DVec3::new(2.5, 50.0, 0.0)), Some(DVec3::new(2.5, 150.0, 0.0))], false, None);
    assert!(r.ok(), "{:?}", r.problems);
    assert_eq!(r.lanes.len(), 3);
    assert!(way::gaps(&net, &r.lanes).is_empty());
}

/// The way picked path by path as in OMSI 2's editor: a path clicked after the end comes
/// with the paths to it, one before the start goes first, another branch at a junction
/// takes the place of the one it goes round, and a path of the way clicked is taken out.
#[test]
fn a_way_picked_by_hand() {
    let (net, id) = junction_net();
    let ids = |lanes: &[usize]| lanes.iter().map(|l| net.lanes[*l].key.id).collect::<Vec<_>>();
    let mut w = way::with_lane(&net, &[], id[&1]);
    assert_eq!(ids(&w), vec![1]);
    // after the end: the connector and the straight way filled in
    w = way::with_lane(&net, &w, id[&5]);
    assert_eq!(ids(&w), vec![1, 2, 3, 5]);
    // before the start (a way before the first stop)
    w = way::with_lane(&net, &w, id[&6]);
    assert_eq!(ids(&w), vec![6, 1, 2, 3, 5]);
    // the detour in place of the straight way
    w = way::with_lane(&net, &w, id[&4]);
    assert_eq!(ids(&w), vec![6, 1, 2, 4, 5]);
    assert!(way::gaps(&net, &w).is_empty());
    // the first taken out again
    w = way::with_lane(&net, &w, id[&6]);
    assert_eq!(ids(&w), vec![1, 2, 4, 5]);
    // the stops found along it, the way running on past the last
    let at = |pts: &[(f64, f64)]| pts.iter().map(|p| Some(DVec3::new(p.0, p.1, 0.0))).collect::<Vec<_>>();
    let r = way::along(&net, &w, &at(&[(2.5, 50.0), (2.5, 150.0)]), false);
    assert!(r.ok() && r.by_hand, "{:?}", r.problems);
    assert_eq!(r.stops.iter().map(|s| s.0).collect::<Vec<_>>(), vec![0, 3]);
    assert!((r.legs[0] - (50.0 + 1.0 + net.lanes[id[&4]].length() + 30.0)).abs() < 1e-6, "{:?}", r.legs);
    // a stop the way does not pass
    let r = way::along(&net, &w, &at(&[(2.5, 50.0), (40.0, 150.0)]), false);
    assert_eq!(r.problems, vec![route::Problem::OffWay(1)]);
}

/// A path clicked past the end of the way is added after the end, even where it leads round
/// the block back into the way: the way does not turn back to the start of the line (#135).
#[test]
fn a_path_past_the_end_does_not_loop_back_to_the_start() {
    let tile = (0, 0);
    let mut net = Network::default();
    let p = |pts: &[(f64, f64)]| pts.iter().map(|q| DVec3::new(q.0, q.1, 0.0)).collect::<Vec<_>>();
    let mut add = |id: i64, pts: Vec<DVec3>| {
        let len: f64 = pts.windows(2).map(|w| (w[1] - w[0]).length()).sum();
        net.add(PathKey { tile, id, path: 0 }, pts, len, id as usize, 0, (true, false));
    };
    add(1, p(&[(0.0, 0.0), (0.0, 100.0)]));
    add(2, p(&[(0.0, 100.0), (0.0, 200.0)]));
    add(3, p(&[(0.0, 200.0), (0.0, 300.0)]));
    // round the block from the end of 3 back into the start of 2
    add(4, p(&[(0.0, 300.0), (0.0, 320.0), (-20.0, 340.0), (-60.0, 340.0), (-80.0, 320.0), (-80.0, 80.0), (-60.0, 60.0), (-20.0, 60.0), (0.0, 80.0), (0.0, 100.0)]));
    net.link();
    let id: std::collections::HashMap<i64, usize> = (1..=4).map(|i| (i, net.by_key[&PathKey { tile, id: i, path: 0 }][0])).collect();
    assert!(net.lanes[id[&4]].next.contains(&id[&2]), "the block leads back into the way");
    let ids = |lanes: &[usize]| lanes.iter().map(|l| net.lanes[*l].key.id).collect::<Vec<_>>();
    let w = way::with_lane(&net, &[id[&1], id[&2]], id[&3]);
    assert_eq!(ids(&w), vec![1, 2, 3]);
    // and the path after it too
    let w = way::with_lane(&net, &w, id[&4]);
    assert_eq!(ids(&w), vec![1, 2, 3, 4]);
    // a gap in the way is mended by a path clicked in it
    let w = way::with_lane(&net, &[id[&1], id[&3]], id[&2]);
    assert_eq!(ids(&w), vec![1, 2, 3]);
}

/// A way not found all the way keeps the part found, up to the stop it could not go on
/// from: the rest is picked by hand from there (#135).
#[test]
fn a_way_found_part_of_the_way_keeps_that_part() {
    let tile = (0, 0);
    let mut net = Network::default();
    let p = |pts: &[(f64, f64)]| pts.iter().map(|q| DVec3::new(q.0, q.1, 0.0)).collect::<Vec<_>>();
    let mut add = |id: i64, pts: Vec<DVec3>| {
        let len: f64 = pts.windows(2).map(|w| (w[1] - w[0]).length()).sum();
        net.add(PathKey { tile, id, path: 0 }, pts, len, id as usize, 0, (true, false));
    };
    add(1, p(&[(0.0, 0.0), (0.0, 100.0)]));
    add(2, p(&[(0.0, 100.0), (0.0, 200.0)]));
    // (10 m on from the end of 2: not joined)
    add(3, p(&[(0.0, 210.0), (0.0, 300.0)]));
    net.link();
    let at = |pts: &[(f64, f64)]| pts.iter().map(|p| Some(DVec3::new(p.0, p.1, 0.0))).collect::<Vec<_>>();
    let r = route::find(&net, &at(&[(2.5, 20.0), (2.5, 150.0), (2.5, 250.0)]), false, None);
    assert_eq!(r.problems, vec![route::Problem::NoWay(1)]);
    assert!(!r.ok());
    assert_eq!(r.lanes.iter().map(|l| net.lanes[*l].key.id).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(r.stops.len(), 2);
}

/// A trip's paths picked by hand are kept as they are when saved and read again: its track
/// says so in a line the game passes over, and it reads back the same.
#[test]
fn a_track_picked_by_hand_reads_back() {
    let mut tt = Timetable::default();
    let out = scratch("byhand");
    let line = tt.add_line("4");
    let trip = tt.add_trip(&line, "4_A", vec![1, 2]);
    let entries = vec![TrackEntry { values: vec![10.0, 0.0, 0.0, 3.0, 50.0, 0.0] }, TrackEntry { values: vec![11.0, 1.0, 0.0, 7.0, 12.5, 0.0] }];
    tt.set_by_hand(&trip, Some((entries.clone(), Vec::new(), Vec::new())));
    assert!(tt.by_hand(&trip));
    save_to(&mut tt, &out, &[]).unwrap();
    let text = std::fs::read_to_string(out.join("TTData").join("4_A.ttr")).unwrap();
    assert!(text.contains(BY_HAND));
    let back = TimetableData::load(&out);
    assert!(back.errors.is_empty(), "{:?}", back.errors);
    assert_eq!(back.tracks[0].entries, entries);
    let again = Timetable::load(&out, &[]);
    assert!(again.by_hand("4_a"));
    // renamed, it stays picked by hand; found automatically again, it is not
    tt.rename_trip(&trip, "4_B").unwrap();
    assert!(tt.by_hand("4_B") && !tt.by_hand("4_A"));
    tt.set_by_hand("4_B", None);
    assert!(!tt.by_hand("4_B") && tt.reroute.contains("4_b"));
    let _ = std::fs::remove_dir_all(&out);
}

/// The time from stop to stop set in a profile: the stop before keeps its time, the times
/// after move along and the trip's time with them; a second profile, and the departures
/// that ran to a profile taken away run to the first (#116).
#[test]
fn the_time_from_stop_to_stop() {
    let mut p = omsi_timetable::TripProfile { name: "standard".into(), factor: 12.0, ..Default::default() };
    let legs = [100.0, 100.0, 100.0];
    // 0, 4, 8, 12: the leg into stop 2 from 4 to 6 minutes
    profile::set_leg(&mut p, 4, &legs, 2, 6.0);
    let t: Vec<f32> = stop_times(4, &legs, &p).iter().map(|x| x.0).collect();
    assert_eq!(t, vec![0.0, 4.0, 10.0, 14.0]);
    assert_eq!(p.factor, 14.0);
    // the last leg: the trip's time follows, nothing else moves
    profile::set_leg(&mut p, 4, &legs, 3, 1.5);
    let t: Vec<f32> = stop_times(4, &legs, &p).iter().map(|x| x.0).collect();
    assert_eq!(t, vec![0.0, 4.0, 10.0, 11.5]);
    assert_eq!(p.factor, 11.5);
    // the first leg: the later stops move with it
    profile::set_leg(&mut p, 4, &legs, 1, 2.0);
    let t: Vec<f32> = stop_times(4, &legs, &p).iter().map(|x| x.0).collect();
    assert_eq!(t, vec![0.0, 2.0, 8.0, 9.5]);
    profile::set_total(&mut p, 4, 20.0);
    assert_eq!(stop_times(4, &legs, &p)[3].0, 20.0);
    // a second profile; the departures follow when one is taken away
    let mut tt = Timetable::default();
    let line = tt.add_line("9");
    let trip = tt.add_trip(&line, "9_A", vec![1, 2, 3, 4]);
    tt.trip_mut(&trip).unwrap().profiles[0] = p.clone();
    assert_eq!(tt.add_profile(&trip, 0), Some(1));
    assert_eq!(tt.add_profile(&trip, 0), Some(2));
    let names: Vec<String> = tt.trip(&trip).unwrap().profiles.iter().map(|p| p.name.clone()).collect();
    assert_eq!(names, vec!["standard", "standard 2", "standard 3"]);
    tt.lines[0].tours.push(omsi_timetable::Tour { number: "1".into(), ai_group: String::new(), extra: ALL_DAYS.to_string(), trips: (0..3).map(|k| omsi_timetable::TourTrip { trip: trip.clone(), profile: k, departure: 300.0 + k as f32 * 30.0 }).collect() });
    tt.remove_profile(&trip, 1);
    assert_eq!(tt.lines[0].tours[0].trips.iter().map(|x| x.profile).collect::<Vec<_>>(), vec![0, 0, 1]);
    // the profiles as OMSI 2 reads them
    let back = omsi_timetable::Trip::parse(&omsi_cfg::CfgFile::from_str(format!("{trip}.ttp"), &trip_text(tt.trip(&trip).unwrap())));
    assert_eq!(back.profiles, tt.trip(&trip).unwrap().profiles);
}

/// The ways OMSI 2 serves a stop, each said in its own words.
#[test]
fn every_way_a_stop_is_served_has_a_name() {
    let mut names: Vec<&str> = crate::stops::StopKind::SERVE.iter().map(|v| crate::stops::StopKind::of_serve(*v).unwrap()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 5);
    assert!(crate::stops::StopKind::SERVE.contains(&2));
}

/// A junction a chrono scenario puts onto the map (active today, so the view draws it) is in
/// the network, and its lanes are drawn: a way could not be picked through it (#147).
#[test]
fn a_junction_put_in_by_a_chrono_scenario_has_lanes() {
    let root = scratch("chrono-lanes");
    let sco = omsi_cfg::resolve_path(&root, "Sceneryobjects\\Test\\junction.sco");
    std::fs::create_dir_all(sco.parent().unwrap()).unwrap();
    // one car lane, 10 m straight on
    std::fs::write(&sco, "[friendlyname]\njunction\n\n[path]\n0\n0\n0\n0\n0\n10\n0\n0\n0\n3\n0\n0\n").unwrap();
    let mut doc = crate::selection::tests::flat_map(1);
    let obj = omsi_map::MapObject { file: "Sceneryobjects\\Test\\junction.sco".into(), id: 7, pos: [100.0, 100.0, 0.0], ..Default::default() };
    let key = PathKey { tile: (0, 0), id: 7, path: 0 };
    assert!(!Network::build(&doc, &mut Files::new(vec![root.clone()])).by_key.contains_key(&key));
    doc.tiles.get_mut(&(0, 0)).unwrap().chrono.push(omsi_map::Tile { objects: vec![obj], ..Default::default() });
    let net = Network::build(&doc, &mut Files::new(vec![root.clone()]));
    let lane = net.by_key.get(&key).and_then(|l| l.first()).map(|&i| &net.lanes[i]).expect("the chrono junction's lane");
    assert!((lane.length() - 10.0).abs() < 0.1, "{}", lane.length());
    let _ = std::fs::remove_dir_all(&root);
}

/// A waypoint leads the way between two stops over its path, the rest found as ever; it stays
/// with its stop when stops are put in or taken out.
#[test]
fn a_waypoint_leads_the_way() {
    use super::via::{self, Via};
    let (net, id) = junction_net();
    let ids = |r: &route::Route| r.lanes.iter().map(|l| net.lanes[*l].key.id).collect::<Vec<_>>();
    let at = |pts: &[(f64, f64)]| pts.iter().map(|p| Some(DVec3::new(p.0, p.1, 0.0))).collect::<Vec<_>>();
    let stops = at(&[(2.5, 50.0), (2.5, 150.0)]);
    let straight = route::find(&net, &stops, false, None);
    assert_eq!(ids(&straight), vec![1, 2, 3, 5]);
    let v = |lane: i64| Via { after: 0, stop: 11, path: net.lanes[id[&lane]].key };
    let r = route::find_via(&net, &stops, false, None, &via::lanes(&net, &[v(4)]));
    assert!(r.ok(), "{:?}", r.problems);
    assert_eq!(ids(&r), vec![1, 2, 4, 5]);
    assert_eq!((r.stops.len(), r.legs.len()), (2, 1));
    assert_eq!(r.stops[1].0, 3);
    assert!((r.legs[0] - (50.0 + 1.0 + net.lanes[id[&4]].length() + 30.0)).abs() < 1e-6, "{:?}", r.legs);
    // one on the way already, on the first stop's own path or the last's, changes nothing
    for l in [1, 3, 5] {
        let r = route::find_via(&net, &stops, false, None, &via::lanes(&net, &[v(l)]));
        assert_eq!((ids(&r), r.legs.clone()), (ids(&straight), straight.legs.clone()), "via {l}");
    }
    // a path gone from the map is passed over; one that leads nowhere is said
    let gone = Via { path: PathKey { tile: (0, 0), id: 999, path: 0 }, ..v(4) };
    assert!(via::lanes(&net, &[gone]).is_empty());
    let r = route::find_via(&net, &stops, false, None, &via::lanes(&net, &[v(6)]));
    assert_eq!(r.problems, vec![route::Problem::NoWay(0)]);

    let mut tt = Timetable::default();
    let line = tt.add_line("4");
    let trip = tt.add_trip(&line, "4_A", vec![10, 11, 12, 13]);
    tt.set_vias(&trip, vec![Via { after: 1, ..v(4) }]);
    let before = tt.clone();
    // a stop put in before it, then its own taken out: on from the stop before
    tt.trip_mut(&trip).unwrap().stations = vec![9, 10, 11, 12, 13];
    assert_eq!(tt.vias(&trip).iter().map(|v| v.after).collect::<Vec<_>>(), vec![2]);
    tt.vias_without_stop(&trip, 2);
    tt.trip_mut(&trip).unwrap().stations = vec![9, 10, 12, 13];
    assert_eq!(tt.vias(&trip).iter().map(|v| (v.after, v.stop)).collect::<Vec<_>>(), vec![(1, 10)]);
    assert!(!before.same_content(&tt));
    tt.rename_trip(&trip, "4_B").unwrap();
    assert_eq!(tt.vias("4_b").len(), 1);
}

/// A straight road of 100 m pieces (IDCodes 1 to 6) with a way round pieces 3 and 4 (11 to 13),
/// driven on the right.
pub(crate) fn road_net() -> Network {
    let mut net = Network::default();
    let mut add = |id: i64, a: (f64, f64), b: (f64, f64)| net.add(PathKey { tile: (0, 0), id, path: 0 }, vec![DVec3::new(a.0, a.1, 0.0), DVec3::new(b.0, b.1, 0.0)], (DVec3::new(b.0, b.1, 0.0) - DVec3::new(a.0, a.1, 0.0)).length(), 0, 0, (true, false));
    for i in 0..6 {
        add(i + 1, (i as f64 * 100.0, 0.0), ((i + 1) as f64 * 100.0, 0.0));
    }
    add(11, (200.0, 0.0), (250.0, 40.0));
    add(12, (250.0, 40.0), (350.0, 40.0));
    add(13, (350.0, 40.0), (400.0, 0.0));
    net.link();
    net
}

/// A road of five pieces with two lanes each way of driving (path 0 at y 0, path 1 at 3.5), and a
/// way round of 400 m from lane 0's third piece to its fifth.
fn two_lanes() -> (Network, impl Fn(i64, usize) -> usize) {
    let mut net = Network::default();
    let mut add = |id: i64, path: usize, pts: Vec<(f64, f64)>, spline: bool| {
        let p: Vec<DVec3> = pts.iter().map(|&(x, y)| DVec3::new(x, y, 0.0)).collect();
        let len = p.windows(2).map(|w| (w[1] - w[0]).length()).sum();
        net.add(PathKey { tile: (0, 0), id, path }, p, len, 0, 0, (spline, false));
    };
    for i in 0..5 {
        for (path, y) in [(0, 0.0), (1, 3.5)] {
            add(i + 1, path, vec![(i as f64 * 100.0, y), ((i + 1) as f64 * 100.0, y)], true);
        }
    }
    add(20, 0, vec![(300.0, 0.0), (310.0, -2.0), (350.0, -190.0), (390.0, -2.0), (400.0, 0.0)], false);
    net.link();
    let by: std::collections::HashMap<(i64, usize), usize> = net.lanes.iter().enumerate().filter(|(_, l)| !l.against).map(|(i, l)| ((l.key.id, l.key.path), i)).collect();
    (net, move |id, path| by[&(id, path)])
}

#[test]
fn an_edit_goes_on_after_the_path_chosen() {
    let (net, l) = two_lanes();
    let old: Vec<usize> = (1..=5).map(|i| l(i, 0)).collect();
    // the lane beside is kept to until the way ends, then left again
    let e = way::go_on(&net, &old, 1, l(3, 1), None, false);
    assert_eq!(e.lanes[..2], old[..2], "nothing changes before it");
    assert_eq!(e.lanes[e.at], l(3, 1));
    assert!(e.lanes.contains(&l(4, 1)), "{:?}", e.lanes);
    assert_eq!(e.lanes.last(), old.last());
    assert!(way::gaps(&net, &e.lanes).is_empty(), "{:?}", e.lanes);
    // the next click goes on from there: back to the other lane where it is wanted
    let f = way::go_on(&net, &e.lanes, e.at, l(4, 0), None, false);
    assert!(way::gaps(&net, &f.lanes).is_empty(), "{:?}", f.lanes);
    assert_eq!(f.lanes[f.at..], [l(4, 0), l(5, 0)]);
    // a lane change on the very road chosen
    let g = way::go_on(&net, &old, 1, l(2, 1), None, false);
    assert_eq!(g.lanes[..3], [l(1, 0), l(2, 0), l(2, 1)]);
    assert!(way::gaps(&net, &g.lanes).is_empty());
}

#[test]
fn a_waypoint_needs_one_click_wherever_it_lies() {
    let (net, l) = two_lanes();
    let old: Vec<usize> = (1..=5).map(|i| l(i, 0)).collect();
    let whole = |v: &[usize]| way::gaps(&net, v).is_empty();
    // a way without stops: past the end, before the start, the first of a way
    let e = way::over(&net, &old[..2], l(5, 0), &[]).unwrap();
    assert_eq!(e.lanes, old);
    let e = way::over(&net, &old[2..], l(1, 0), &[]).unwrap();
    assert_eq!(e.lanes, old);
    assert_eq!(way::over(&net, &[], l(2, 0), &[]).unwrap().lanes, [l(2, 0)]);
    // one with stops: the lane beside is driven to its end, both stops stay on theirs
    let at = |lane: usize, along: f64| route::StopOn { lane, along, off: 3.0, right: true };
    let way_of = |lanes: &[usize], stops: &[(usize, f64)]| {
        let stops: Vec<(usize, route::StopOn)> = stops.iter().map(|&(k, a)| (k, at(lanes[k], a))).collect();
        let legs = stops.windows(2).map(|w| way::metres(&net, &lanes[w[0].0..=w[1].0], w[0].1.along, w[1].1.along)).collect();
        route::Route { lanes: lanes.to_vec(), stops, legs, ways: Some(route::Ways::Road), ..Default::default() }
    };
    let over = |r: &route::Route, x: usize| {
        let p = steer::place(&net, r, &[], &[x]).unwrap();
        (p.after, steer::led(&net, r, &[(p.after, vec![x])]).unwrap())
    };
    let (_, e) = over(&way_of(&old, &[(0, 50.0), (4, 50.0)]), l(3, 1));
    assert!(e.lanes[0] == old[0] && e.lanes.contains(&l(3, 1)) && e.lanes.last() == old.last() && whole(&e.lanes), "{:?}", e.lanes);
    assert!((e.legs[0] - 400.0).abs() < 1e-6, "{:?}", e.legs);
    // a detour goes with the one click, wherever past it that lies
    let round = vec![l(1, 0), l(2, 0), l(3, 0), l(20, 0), l(5, 0)];
    for x in [l(3, 1), l(4, 0), l(4, 1)] {
        let (_, e) = over(&way_of(&round, &[(0, 50.0), (4, 50.0)]), x);
        assert!(e.lanes.contains(&x) && !e.lanes.contains(&l(20, 0)) && whole(&e.lanes), "{:?}", e.lanes);
    }
    // a stop on the detour is not left out with it
    let stops = way_of(&round, &[(0, 50.0), (3, 200.0), (4, 50.0)]);
    let (_, e) = over(&stops, l(2, 1));
    assert!(e.lanes.contains(&l(20, 0)) && e.stops.len() == 3 && whole(&e.lanes), "{:?}", e.lanes);
    // (driven to its end the lane beside does not meet the detour's start: said, not led on loosely)
    assert!(matches!(steer::led(&net, &stops, &[(0, vec![l(3, 1)])]), Err((0, steer::Why::Apart(x, y, _))) if (x, y) == (l(3, 1), l(20, 0))));
    // on the way already
    assert_eq!(steer::place(&net, &way_of(&old, &[(0, 50.0), (4, 50.0)]), &[], &[l(3, 0)]), Err(steer::Why::Already));
}

/// A trip changed from type 1 to type 2 and back goes the same way, and one with no way through
/// its stops is named before it is saved.
#[test]
fn a_trips_type_can_be_chosen() {
    let (out, mut tt) = authored("choose-type");
    let ids = |tt: &Timetable, t: &str| tt.track(t).unwrap().entries.iter().map(|e| e.values[0] as i64).collect::<Vec<_>>();
    let was = ids(&tt, "B");
    assert!(tt.on_track("B"));
    tt.set_on_track("B", false);
    assert!(!tt.on_track("B") && tt.by_hand("B") && tt.on_track("A"));
    assert_eq!((ids(&tt, "B"), ids(&tt, "A")), (was.clone(), was), "its way stays, and the trip it shared it with");
    save_to(&mut tt, &out, &[(0, 0)]).unwrap();
    let read = |n: &str| omsi_timetable::Trip::load(&out.join("TTData").join(format!("{n}.ttp"))).unwrap();
    assert_eq!((read("B").stations.len(), read("B").stations_legacy.len(), read("A").stations_legacy.len()), (3, 0, 3));
    let mut tt = Timetable::load(&out, &[(0, 0)]);
    assert!(!tt.on_track("B") && tt.without_way().is_empty());
    tt.set_on_track("B", true);
    assert_eq!(tt.without_way(), vec!["B".to_string()], "not placed on its track yet");
    let at = |entry: usize| placed::Placed { entry, off: -3.0, along: 50.0 };
    let track = tt.track("B").unwrap().entries.clone();
    tt.set_by_hand("B", Some((track, Vec::new(), vec![at(0), at(1), at(5)])));
    assert!(tt.without_way().is_empty());
    save_to(&mut tt, &out, &[(0, 0)]).unwrap();
    assert_eq!((read("B").stations.len(), read("B").stations_legacy.len(), read("B").display_name.as_str()), (0, 3, "B"));
}

/// A stop standing on a spline is found where it stands, and gets into the stop list.
#[test]
fn a_stop_on_a_spline_is_a_stop_too() {
    let _map = crate::doc::one_map();
    let mut doc = crate::doc::tests::sample_map(&crate::doc::tests::scratch("tt-stop-on-spline"));
    let tile = &mut doc.tiles.get_mut(&(0, 0)).unwrap().tile;
    let on = tile.splines.len();
    tile.splines.push(omsi_map::MapSpline { file: "Splines\\road.sli".into(), id: 9001, pos: [50.0, 50.0, 0.0], length: 80.0, ..Default::default() });
    let strings = ["On the road", "50", "30", "40", "30", "0", ""].map(String::from).to_vec();
    tile.spline_attachments.push(omsi_map::SplineAttachment { file: "Sceneryobjects\\Generic\\bus_stop.sco".into(), id: 9002, spline_index: on as i32, strings, ..Default::default() });
    let at = stop_world(&doc, &mut Files::default(), 9002).expect("it stands on the road");
    assert!((at.truncate() - glam::DVec2::new(50.0, 50.0)).length() < 80.1, "{at}");
    let e = stop_entries(&doc, &[((0, 0), 9002)]);
    assert_eq!((e.len(), e[0].name.as_str(), e[0].object_id, e[0].params[0]), (1, "On the road", 9002, 40.0));
}

#[test]
fn a_lane_change_is_not_counted_twice() {
    let (net, l) = two_lanes();
    let at = |x: usize| Some(net.lanes[x].point_at(net.lanes[x].length() * 0.5));
    let straight: Vec<usize> = (1..=5).map(|i| l(i, 0)).collect();
    let over = vec![l(1, 0), l(2, 0), l(2, 1), l(3, 1), l(4, 1), l(5, 1)];
    let a = way::along(&net, &straight, &[at(l(1, 0)), at(l(5, 0))], false);
    let b = way::along(&net, &over, &[at(l(1, 0)), at(l(5, 1))], false);
    assert!(a.ok() && b.ok() && a.length() > 1.0);
    assert!((a.length() - b.length()).abs() < 1.0, "{} {}", a.length(), b.length());
}

#[test]
fn a_gap_is_joined_up() {
    let (net, l) = two_lanes();
    let broken = vec![l(1, 0), l(2, 0), l(5, 0)];
    assert_eq!(way::gaps(&net, &broken).len(), 1);
    assert_eq!(way::join(&net, &broken, 1).unwrap(), (1..=5).map(|i| l(i, 0)).collect::<Vec<_>>());
    assert!(way::join(&net, &broken, 2).is_none() && way::join(&net, &[l(5, 0), l(1, 0)], 0).is_none());
}

#[test]
fn another_lane_leaves_a_detour_out() {
    let (net, l) = two_lanes();
    let old = vec![l(1, 0), l(2, 0), l(3, 0), l(20, 0), l(5, 0)];
    assert!(way::gaps(&net, &old).is_empty());
    let e = way::go_on(&net, &old, 1, l(3, 1), None, false);
    assert!(!e.lanes.contains(&l(20, 0)), "{:?}", e.lanes);
    assert!(way::gaps(&net, &e.lanes).is_empty() && e.lanes.last() == old.last(), "{:?}", e.lanes);
    // (kept when asked for)
    let k = way::go_on(&net, &old, 1, l(3, 1), None, true);
    assert!(k.lanes.contains(&l(20, 0)) && way::gaps(&net, &k.lanes).is_empty(), "{:?}", k.lanes);
    // begun further back
    let b = way::begin_at(&net, &old[2..], l(1, 1));
    assert!(b.lanes[0] == l(1, 1) && b.lanes.ends_with(&old[2..]) && way::gaps(&net, &b.lanes).is_empty(), "{:?}", b.lanes);
}

#[test]
fn the_lane_seen_under_the_cursor_is_picked() {
    let mut net = Network::default();
    let mut add = |id: i64, path: usize, y: f64, z: f64, d: i32| net.add(PathKey { tile: (0, 0), id, path }, vec![DVec3::new(0.0, y, z), DVec3::new(100.0, y, z)], 100.0, 0, d, (true, false));
    // a bridge 8 m up with lanes at 0, 5 and 10, a road under it with a lane at 14
    for (p, y) in [(0, 0.0), (1, 5.0), (2, 10.0)] {
        add(1, p, y, 8.0, 0);
    }
    add(2, 0, 14.0, 0.0, 0);
    net.link();
    let key = |i: usize| (net.lanes[i].key.id, net.lanes[i].key.path);
    let eye = DVec3::new(50.0, -30.0, 38.0);
    for (p, y) in [(0usize, 0.4), (1, 5.9), (2, 9.0)] {
        let hit = way::lanes_under(&net, (eye, DVec3::new(50.0, y, 8.0) - eye), 4.0, route::Ways::Road);
        assert_eq!(hit.first().map(|&i| key(i)), Some((1, p)), "{hit:?}");
    }
    // past the bridge's edge the road below is seen
    let hit = way::lanes_under(&net, (DVec3::new(50.0, 40.0, 30.0), DVec3::new(0.0, -26.0, -30.0)), 4.0, route::Ways::Road);
    assert_eq!(hit.first().map(|&i| key(i)), Some((2, 0)));
    assert!(way::lanes_under(&net, (DVec3::new(50.0, 40.0, 30.0), -DVec3::Z), 4.0, route::Ways::Road).is_empty());
}

/// A timetable as another program wrote it: trip A round by 11 to 13 (its track runs on to the
/// end of the road), and trip B on A's track.
pub(crate) fn authored(name: &str) -> (std::path::PathBuf, Timetable) {
    let out = scratch(name);
    let dir = out.join("TTData");
    let row = |id: i64, entry: usize, along: f64| format!("[station]\n{id}\n{entry}\nS{id}\n0\n3.000\n{}\n{along:.3}\n0.000\n\n", entry as f64 * 100.0);
    let trip = |shown: &str| format!("Created with Omsi\n\n[trip]\n{shown}\nEnd\n7\n\n{}{}{}[profile]\nstandard\n5.000\n", row(1, 0, 50.0), row(2, 1, 50.0), row(3, 5, 50.0));
    std::fs::write(dir.join("A.ttp"), trip("A")).unwrap();
    std::fs::write(dir.join("B.ttp"), trip("A")).unwrap();
    let ids = [1, 2, 11, 12, 13, 5, 6];
    std::fs::write(dir.join("A.ttr"), ids.iter().map(|i| format!("[track_entry]\n{i}\n0\n0\n0\n100.0\n0\n\n")).collect::<String>()).unwrap();
    let mut tt = Timetable::load(&out, &[(0, 0)]);
    for (id, name) in [(1, "One"), (2, "Two"), (3, "Three"), (4, "Four"), (5, "Five")] {
        tt.stops.push(BusStopEntry { name: name.into(), group: 0, object_id: id, params: [70.0, 0.0, 0.0] });
    }
    (out, tt)
}

/// Where the stops of [`authored`] stand: 4 beside the way round, 5 beside the road it leaves.
pub(crate) fn stand(id: i64) -> Option<DVec3> {
    let x = |x: f64, y: f64| Some(DVec3::new(x, y, 0.0));
    match id {
        1 => x(50.0, -3.0),
        2 => x(150.0, -3.0),
        3 => x(450.0, -3.0),
        4 => x(300.0, 37.0),
        5 => x(300.0, -3.0),
        _ => None,
    }
}

fn shown(net: &Network, tt: &Timetable, trip: &str) -> route::Route {
    let pos: Vec<_> = tt.trip(trip).unwrap().stations.iter().map(|id| stand(*id)).collect();
    way::of_trip(net, tt, trip, &[(0, 0)], &pos, false)
}

fn ids_of(net: &Network, r: &route::Route) -> Vec<i64> {
    r.lanes.iter().map(|&l| net.lanes[l].key.id).collect()
}

fn keep(net: &Network, tt: &mut Timetable, trip: &str) {
    let r = shown(net, tt, trip);
    assert!(r.ok(), "{:?}", r.problems);
    let ids = tt.trip(trip).unwrap().stations.clone();
    let was = tt.track(trip).unwrap().entries.clone();
    tt.set_route(trip, r.track(net, &[(0, 0)]), r.links(net, &[(0, 0)], &ids), r.placed());
    tt.follow(net, &[(0, 0)], trip, &was, false, stand);
}

#[test]
fn a_shared_track_is_changed_for_all_or_copied() {
    let net = road_net();
    let straight = |tt: &mut Timetable| tt.set_vias("A", vec![via::Via { after: 1, stop: 2, path: PathKey { tile: (0, 0), id: 3, path: 0 } }]);
    let entries = |tt: &Timetable, t: &str| tt.placed[&t.to_lowercase()].iter().map(|p| p.entry).collect::<Vec<_>>();
    // for all: the other trip's stops lie where the track has them now, in its file too
    let (out, mut tt) = authored("share-all");
    assert_eq!(tt.sharers("A"), vec!["B".to_string()]);
    straight(&mut tt);
    keep(&net, &mut tt, "A");
    assert_eq!((tt.track_of("B"), ids_of(&net, &shown(&net, &tt, "B"))), ("A", vec![1, 2, 3, 4, 5, 6]));
    assert_eq!(entries(&tt, "B"), vec![0, 1, 4]);
    save_to(&mut tt, &out, &[(0, 0)]).unwrap();
    let mut tt = Timetable::load(&out, &[(0, 0)]);
    assert_eq!((entries(&tt, "B"), entries(&tt, "A"), tt.tracks.len()), (vec![0, 1, 4], vec![0, 1, 4], 1));
    // the first stop of one taken out: the track runs on for the other
    tt.trip_mut("A").unwrap().stations = vec![2, 3];
    tt.touch_route("A");
    keep(&net, &mut tt, "A");
    assert_eq!((ids_of(&net, &shown(&net, &tt, "A")), entries(&tt, "B")), (vec![1, 2, 3, 4, 5, 6], vec![0, 1, 4]));
    let _ = std::fs::remove_dir_all(&out);
    // a trip whose stop the changed track leaves out keeps the old one
    let (out, mut tt) = authored("share-left");
    tt.trip_mut("B").unwrap().stations = vec![1, 2, 4, 3];
    tt.touch_route("B");
    keep(&net, &mut tt, "B");
    straight(&mut tt);
    keep(&net, &mut tt, "A");
    assert_eq!((tt.track_of("A"), tt.track_of("B")), ("A", "B"));
    assert_eq!(ids_of(&net, &shown(&net, &tt, "B")), vec![1, 2, 11, 12, 13, 5, 6]);
    assert_eq!(tt.trip("B").unwrap().stations, vec![1, 2, 4, 3]);
    let _ = std::fs::remove_dir_all(&out);
    // a copy under a new name: only its trip drives it, also when read again
    let (out, mut tt) = authored("share-copy");
    let was = std::fs::read(out.join("TTData/A.ttr")).unwrap();
    assert_eq!((tt.copy_track("A", "a"), tt.copy_track("A", "B"), tt.copy_track("A", "x?"), tt.copy_track("A", " ")), (None, None, None, None));
    assert_eq!(tt.copy_track("A", "A straight").as_deref(), Some("A straight"));
    straight(&mut tt);
    keep(&net, &mut tt, "A");
    save_to(&mut tt, &out, &[(0, 0)]).unwrap();
    assert_eq!(std::fs::read(out.join("TTData/A.ttr")).unwrap(), was);
    let mut tt = Timetable::load(&out, &[(0, 0)]);
    assert_eq!((tt.track_of("A"), tt.track_of("B")), ("A straight", "A"));
    assert_eq!(ids_of(&net, &shown(&net, &tt, "A")), vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(ids_of(&net, &shown(&net, &tt, "B")), vec![1, 2, 11, 12, 13, 5, 6]);
    // picked by hand is the track's: read again it is so for the trip of another name
    let (track, placed) = (tt.track("A").unwrap().entries.clone(), tt.placed["a"].clone());
    tt.set_by_hand("A", Some((track, Vec::new(), placed)));
    save_to(&mut tt, &out, &[(0, 0)]).unwrap();
    let tt = Timetable::load(&out, &[(0, 0)]);
    assert_eq!((tt.by_hand("A"), tt.by_hand("B")), (true, false));
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn a_trip_of_another_program_keeps_its_way_when_edited() {
    let (out, mut tt) = authored("kept");
    let net = road_net();
    let ttp = |n: &str| omsi_timetable::Trip::load(&out.join("TTData").join(format!("{n}.ttp"))).unwrap();
    let was = ttp("A");
    let round = vec![1, 2, 11, 12, 13, 5, 6];
    assert_eq!(tt.trip("A").unwrap().stations, vec![1, 2, 3]);
    assert_eq!(ids_of(&net, &shown(&net, &tt, "A")), round, "its own way, not the shortest, and on past the last stop");
    // its time changed: the stops as they were, to the letter, and no other file
    tt.trip_mut("A").unwrap().profiles[0].factor = 9.0;
    tt.touch_trip("A");
    assert_eq!(tt.changed.iter().cloned().collect::<Vec<_>>(), vec!["a.ttp".to_string()]);
    let before = std::fs::read(out.join("TTData/A.ttr")).unwrap();
    save_to(&mut tt, &out, &[(0, 0)]).unwrap();
    let now = ttp("A");
    assert_eq!((&now.stations_legacy, &now.display_name, now.profiles[0].factor), (&was.stations_legacy, &was.display_name, 9.0));
    assert_eq!(std::fs::read(out.join("TTData/A.ttr")).unwrap(), before);
    // a stop put in on the way round: the way stays
    tt.trip_mut("A").unwrap().stations = vec![1, 2, 4, 3];
    tt.touch_route("A");
    assert_eq!(ids_of(&net, &shown(&net, &tt, "A")), round);
    keep(&net, &mut tt, "A");
    // (the track is as it was, and the trip that shares it drives it still)
    assert_eq!(tt.track_of("B"), "A");
    assert_eq!(tt.track("B").unwrap().entries.len(), 7);
    assert!(tt.links.is_empty(), "the station links are other trips'");
    save_to(&mut tt, &out, &[(0, 0)]).unwrap();
    let now = ttp("A");
    assert_eq!(now.stations_legacy.iter().map(|r| r[0].clone()).collect::<Vec<_>>(), vec!["1", "2", "4", "3"]);
    assert_eq!((now.stations_legacy[0][7].as_str(), now.stations_legacy[2][7].as_str()), ("0.000", "70.000"), "a stop it had keeps its row's last field");
    assert_eq!(ttp("B").stations_legacy, was.stations_legacy);
    // and it can be changed again when read again
    let tt = Timetable::load(&out, &[(0, 0)]);
    assert_eq!(tt.trip("A").unwrap().stations, vec![1, 2, 4, 3]);
    assert_eq!(ids_of(&net, &shown(&net, &tt, "A")), round);
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn waypoints_and_stops_off_the_way_lead_a_trip_of_another_program() {
    let (out, mut tt) = authored("kept-via");
    let net = road_net();
    // a stop beside the straight road: only the stretch round it is found anew
    tt.trip_mut("A").unwrap().stations = vec![1, 2, 5, 3];
    tt.touch_route("A");
    assert_eq!(ids_of(&net, &shown(&net, &tt, "A")), vec![1, 2, 3, 4, 5, 6]);
    // the stop taken out again: the way it had, and its files as they were
    tt.trip_mut("A").unwrap().stations = vec![1, 2, 3];
    tt.touch_route("A");
    keep(&net, &mut tt, "A");
    assert!(tt.kept["a"].as_read(&[1, 2, 3]));
    // a waypoint on the straight road, then none
    tt.set_vias("A", vec![via::Via { after: 1, stop: 2, path: PathKey { tile: (0, 0), id: 3, path: 0 } }]);
    assert_eq!(ids_of(&net, &shown(&net, &tt, "A")), vec![1, 2, 3, 4, 5, 6]);
    keep(&net, &mut tt, "A");
    tt.set_vias("A", Vec::new());
    assert_eq!(ids_of(&net, &shown(&net, &tt, "A")), vec![1, 2, 11, 12, 13, 5, 6]);
    keep(&net, &mut tt, "A");
    // read again after a detour was saved, another stop taken out: the detour stays
    tt.set_vias("A", vec![via::Via { after: 1, stop: 2, path: PathKey { tile: (0, 0), id: 3, path: 0 } }]);
    keep(&net, &mut tt, "A");
    save_to(&mut tt, &out, &[(0, 0)]).unwrap();
    let mut tt = Timetable::load(&out, &[(0, 0)]);
    tt.trip_mut("A").unwrap().stations = vec![2, 3];
    tt.touch_route("A");
    // (from its first path on, trip B driving the same track)
    assert_eq!(ids_of(&net, &shown(&net, &tt, "A")), vec![1, 2, 3, 4, 5, 6]);
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn a_track_that_breaks_is_mended_only_when_asked() {
    let (out, mut tt) = authored("kept-mend");
    let net = road_net();
    let order = [(0, 0)];
    let on_map = std::collections::HashSet::from([1, 2, 5, 6]);
    let mut gone = road_net();
    gone.lanes.retain(|l| l.key.id < 11);
    gone.by_key.clear();
    for i in 0..gone.lanes.len() {
        gone.by_key.entry(gone.lanes[i].key).or_default().push(i);
    }
    gone.link();
    assert!(route::stale_trips(&tt, &gone, &order, &on_map, &[0].into()).is_empty(), "left alone on saving");
    assert_eq!(ids_of(&gone, &shown(&gone, &tt, "A")), vec![1, 2, 3, 4, 5, 6]);
    tt.mend_way("A");
    assert!(!tt.authored("A") && tt.reroute.contains("a"));
    // renamed and deleted, the trip that shares its track keeps it
    let (out2, mut two) = authored("kept-share");
    two.rename_trip("A", "C").unwrap();
    assert_eq!(ids_of(&net, &shown(&net, &two, "B")).len(), 7);
    two.delete_trip("C");
    save_to(&mut two, &out2, &order).unwrap();
    let two = Timetable::load(&out2, &order);
    assert_eq!((two.trips.len(), ids_of(&net, &shown(&net, &two, "B")).len()), (1, 7));
    for d in [out, out2] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn only_the_hole_is_led_over_where_a_path_of_the_track_is_gone() {
    let (out, mut tt) = authored("kept-hole");
    let net = road_net();
    // (the piece in the middle of the way round was laid anew since, under another number)
    let ttr = out.join("TTData/A.ttr");
    let text = std::fs::read_to_string(&ttr).unwrap().replace("[track_entry]\n12\n", "[track_entry]\n99\n");
    std::fs::write(&ttr, text).unwrap();
    let mut read = Timetable::load(&out, &[(0, 0)]);
    std::mem::swap(&mut read.stops, &mut tt.stops);
    let round = vec![1, 2, 11, 12, 13, 5, 6];
    assert_eq!(ids_of(&net, &shown(&net, &read, "A")), round, "not the shorter road");
    read.trip_mut("A").unwrap().stations = vec![1, 3];
    read.touch_route("A");
    assert_eq!(ids_of(&net, &shown(&net, &read, "A")), round, "nor with a stop less");
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn a_trip_takes_the_time_its_way_and_stops_need() {
    use estimate::{estimate, Driving, Light};
    let mut net = road_net();
    let r = route::find(&net, &[stand(1), stand(3)], false, None);
    let d = Driving { top: 50.0, traffic: 0.0, ..Driving::before() };
    let free = estimate(&net, &r, &[true, true], &d, None).unwrap();
    // 400 m at 50 km/h take 28.8 s; pulling away and braking cost some 16 s more
    assert!((40.0..50.0).contains(&free.total()), "{free:?}");
    // a stop between: standing there, and braking and pulling away
    let three = route::find(&net, &[stand(1), stand(2), stand(3)], false, None);
    let stop = estimate(&net, &three, &[true, true, true], &d, None).unwrap();
    assert!(stop.total() > free.total() + 28.0, "{stop:?}");
    let past = estimate(&net, &three, &[true, false, true], &d, None).unwrap();
    assert!((past.total() - free.total()).abs() < 1.0, "driven past: {past:?}");
    // a 20 km/h limit on one piece
    let l = net.by_key[&PathKey { tile: (0, 0), id: 3, path: 0 }].clone();
    l.iter().for_each(|&l| net.lanes[l].limit = Some(20.0));
    let slow = estimate(&net, &r, &[true, true], &d, None).unwrap();
    assert!(slow.total() > free.total() + 9.0, "{slow:?}");
    l.iter().for_each(|&l| net.lanes[l].limit = None);
    // a light red for 30 of 60 s: 7.5 s on average, and half the times braking for it
    let light = Light::of(&[(0, 30.0), (6, 30.0)], None).unwrap();
    assert_eq!((light.red, light.wait), (0.5, 7.5));
    assert_eq!(Light::of(&[(6, 10.0), (0, 5.0)], Some(40.0)).unwrap().red, 0.75, "the last phase lasts the cycle out");
    l.iter().for_each(|&l| net.lanes[l].light = Some(light));
    let lit = estimate(&net, &r, &[true, true], &d, None).unwrap();
    assert!((lit.total() - free.total() - 7.5 - 7.0).abs() < 3.0, "{lit:?}");
    // taken over at every stop: whole minutes for the trip, quarters for the stops
    let mut p = omsi_timetable::TripProfile::default();
    estimate::fix_times(&mut p, &stop, 1.0, None);
    let t = stop_times(3, &three.legs, &p);
    assert!((t[1].1 * 60.0 - (stop.legs[0] + 20.0) as f32).abs() <= 7.5, "{t:?}");
    assert_eq!(t[2].0 as f64, (stop.total() / 60.0).round());
}

/// Every trip of a real map (`OPENMAPPER_TT_MAP`: its global.cfg), nothing written to it.
#[test]
#[ignore]
fn a_real_maps_trips_are_kept() {
    let Some(cfg) = std::env::var_os("OPENMAPPER_TT_MAP").map(std::path::PathBuf::from) else { return };
    let _one = one_map();
    let omsi = omsi_root().unwrap();
    let roots = crate::install::Roots { content: omsi.clone(), omsi: omsi.clone() };
    let t0 = std::time::Instant::now();
    let doc = crate::doc::Document::load_in_place(&roots, &cfg).unwrap();
    let mut files = Files::new(vec![omsi]);
    let net = Network::build(&doc, &mut files);
    eprintln!("{} tiles, {} lanes ({} with a limit, {} with a light), {:.1} s", doc.tiles.len(), net.lanes.len(), net.lanes.iter().filter(|l| l.limit.is_some()).count(), net.lanes.iter().filter(|l| l.light.is_some()).count(), t0.elapsed().as_secs_f64());
    let dir = cfg.parent().unwrap();
    let raw = TimetableData::load(dir);
    let mut tt = doc.timetable.clone();
    let left = doc.global.left_hand_traffic;
    let at: std::collections::HashMap<i64, DVec3> = net.stops.iter().map(|s| (s.1, s.2)).collect();
    let typ1: Vec<String> = raw.trips.iter().filter(|t| !t.stations_legacy.is_empty()).map(|t| t.name.clone()).collect();
    let open = typ1.iter().filter(|n| tt.trip(n).unwrap().stations.len() >= 2).count();
    eprintln!("{} type 1 trips, {open} can be edited", typ1.len());
    // the rows against where the lanes have the stops
    let (mut same_way, mut turned, mut other, mut sides) = (0, 0, 0, [0, 0]);
    let mut others = Vec::new();
    let mut breaks: std::collections::BTreeMap<String, (usize, String)> = Default::default();
    let (mut whole, mut gone, mut broken, mut kept_as_is) = (0, 0, 0, 0);
    let mut not = Vec::new();
    let mut times = Vec::new();
    for n in &typ1 {
        let t = tt.trip(n).unwrap().clone();
        let Some(track) = tt.track(n) else { eprintln!("{n}: no track"); continue };
        let lanes = way::lanes_of_track(&net, &track.entries, &doc.order);
        let k = &tt.kept[&key(n)];
        for (id, p) in t.stations.iter().zip(&k.read.placed) {
            let (Some(q), Some(Some(l))) = (at.get(id), lanes.get(p.entry)) else { continue };
            let l = &net.lanes[*l];
            let (along, off, right) = l.project(q.truncate());
            if (along - p.along).abs() < 1.0 { same_way += 1; sides[(right == (p.off >= 0.0)) as usize] += 1 } else if (l.length() - along - p.along).abs() < 1.0 { turned += 1 } else { other += 1; others.push(format!("{n} {id}: file {:.1}/{:.1} here {along:.1}/{off:.1} of {:.1}", p.along, p.off, l.length())) }
        }
        for (i, e) in track.entries.iter().enumerate().filter(|(i, _)| lanes[*i].is_none()) {
            let (id, path, tile) = (e.values[0] as i64, e.values[1] as usize, doc.order.get(e.values[2] as usize));
            let there = tile.and_then(|t| doc.tiles.get(t)).map(|t| t.tile.splines.iter().find(|s| s.id == id && !s.deleted).map(|s| s.file.clone()).or_else(|| t.tile.objects.iter().find(|o| o.id == id).map(|o| o.file.clone())));
            let what = match there { None => "gone: no tile".into(), Some(None) => "gone: no such id on the tile".to_string(), Some(Some(f)) => format!("gone: path kind {:?}", files.get(&f).and_then(|f| f.paths.get(path).map(|p| p.kind))) };
            let b = breaks.entry(what).or_insert((0, format!("{n} entry {i} id {id}")));
            b.0 += 1;
        }
        for w in lanes.windows(2) {
            let [Some(a), Some(b)] = w else { continue };
            let g = way::gap(&net, *a, *b);
            if g > 0.0 {
                let (la, lb) = (&net.lanes[*a], &net.lanes[*b]);
                let d = lb.pts[0] - *la.pts.last().unwrap();
                let (h, h2) = ((la.pts[la.pts.len() - 1] - la.pts[la.pts.len() - 2]).truncate().normalize_or_zero(), (lb.pts[1] - lb.pts[0]).truncate().normalize_or_zero());
                let (ahead, side) = (h.dot(d.truncate()), h.perp_dot(d.truncate()).abs());
                let turn = h.dot(h2).clamp(-1.0, 1.0).acos().to_degrees();
                let kind = if a == b { "break: same path twice".to_string() } else { format!("break: {} {} {}{}", if ahead.abs() < 3.0 { "end to start" } else if (ahead + la.length()).abs() < 3.0 { "beside" } else { "elsewhere" }, if side < 1.5 { "in line" } else if side < 5.0 { "a lane aside" } else { "far aside" }, if turn < 40.0 { "same heading" } else { "turned" }, if la.against || lb.against { " against" } else { "" }) };
                let b = breaks.entry(kind).or_insert((0, format!("{n} {}/{} -> {}/{} ahead {ahead:.1} side {side:.1} z {:.1} turn {turn:.0}", la.key.id, la.key.path, lb.key.id, lb.key.path, d.z)));
                b.0 += 1;
            }
        }
        let all: Option<Vec<usize>> = lanes.iter().copied().collect();
        match &all {
            Some(l) if way::gaps(&net, l).is_empty() => whole += 1,
            Some(_) => broken += 1,
            None => gone += 1,
        }
        let pos: Vec<Option<DVec3>> = t.stations.iter().map(|id| at.get(id).copied()).collect();
        let r = way::of_trip(&net, &tt, n, &doc.order, &pos, left);
        if r.ok() && Some(&r.lanes) == all.as_ref() { kept_as_is += 1 } else { not.push(format!("{n}: {} of {} paths, gone {}, {:?}", r.lanes.len(), lanes.len(), lanes.iter().filter(|l| l.is_none()).count(), r.problems)) }
        if let (true, Some(p)) = (r.ok(), t.profiles.first()) {
            if let Some(e) = estimate::estimate(&net, &r, &estimate::calls(t.stations.len(), p), &Default::default(), None) {
                times.push((e.total() / 60.0 / p.factor as f64, n.clone(), e, p.factor, r.length() / 1000.0));
            }
        }
    }
    eprintln!("rows: {same_way} along as here (side other/same {sides:?}), {turned} turned, {other} other {:?}", others.iter().step_by((others.len() / 8).max(1)).collect::<Vec<_>>());
    eprintln!("{breaks:#?}");
    eprintln!("tracks: {whole} whole, {broken} with a break, {gone} with paths gone; way kept exactly: {kept_as_is}; not: {:#?}", not.iter().step_by((not.len() / 15).max(1)).collect::<Vec<_>>());
    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    let q = |f: f64| times[((times.len() - 1) as f64 * f) as usize].0;
    eprintln!("estimate / timetable over {}: p10 {:.2} p25 {:.2} median {:.2} p75 {:.2} p90 {:.2}", times.len(), q(0.1), q(0.25), q(0.5), q(0.75), q(0.9));
    for (f, n, e, m, km) in times.iter().step_by((times.len() / 14).max(1)) {
        eprintln!("{f:.2} {n}: {km:.1} km, set {m}, reckoned {:.1} = drive {:.1} lights {:.1} ({}) stops {:.1} traffic {:.1}", e.total() / 60.0, e.drive / 60.0, e.lights / 60.0, e.light_count, e.stands.iter().sum::<f64>() / 60.0, e.traffic / 60.0);
    }
    // every trip's time changed and saved elsewhere: the rest of its file is as it was
    let out = scratch("real");
    let rows: std::collections::HashMap<&str, &Trip> = raw.trips.iter().map(|t| (t.name.as_str(), t)).collect();
    for n in &typ1 {
        if let Some(p) = tt.trip_mut(n).unwrap().profiles.first_mut() {
            p.factor += 1.0;
        }
        tt.touch_trip(n);
    }
    save_to(&mut tt, &out, &doc.order).unwrap();
    for n in &typ1 {
        let (a, b) = (rows[n.as_str()], Trip::load(&out.join("TTData").join(format!("{n}.ttp"))).unwrap());
        // (the way from the start is summed again: its last digit may be rounded the other way)
        let close = |x: &[String], y: &[String]| x.len() == y.len() && x.iter().zip(y).enumerate().all(|(i, (p, q))| p == q || (i == 5 && matches!((p.parse::<f64>(), q.parse::<f64>()), (Ok(p), Ok(q)) if (p - q).abs() < 0.0015)));
        assert_eq!((&a.display_name, &a.terminus, &a.line, a.train_reverse), (&b.display_name, &b.terminus, &b.line, b.train_reverse), "{n}");
        assert!(a.stations_legacy.len() == b.stations_legacy.len() && a.stations_legacy.iter().zip(&b.stations_legacy).all(|(x, y)| close(x, y)), "{n}: {:?} {:?}", a.stations_legacy, b.stations_legacy);
    }
    assert!(!std::fs::read_dir(out.join("TTData")).unwrap().flatten().any(|e| e.path().extension().is_some_and(|x| x == "ttr")), "no track written");
    // a waypoint off the way on a stretch of each: driven, and the stretches beside it stay
    let (mut led, mut refused, mut rest_kept) = (0, 0, 0);
    for n in typ1.iter().step_by(4) {
        let st = tt.trip(n).unwrap().stations.clone();
        let pos: Vec<Option<DVec3>> = st.iter().map(|id| at.get(id).copied()).collect();
        let before = way::of_trip(&net, &tt, n, &doc.order, &pos, left);
        if !before.ok() || st.len() < 5 { continue }
        let i = st.len() / 2;
        let (a, b) = (before.stops[i].0, before.stops[i + 1].0);
        let on: std::collections::HashSet<usize> = before.lanes.iter().copied().collect();
        // (a path that leaves the way there)
        let Some(v) = before.lanes[a..b].iter().flat_map(|&l| net.lanes[l].next.iter().copied()).find(|x| !on.contains(x) && !net.lanes[*x].against && !net.lanes[*x].next.is_empty() && net.lanes[*x].length() > 5.0) else { continue };
        let old = tt.vias(n);
        tt.set_vias(n, vec![via::Via { after: i, stop: st[i], path: net.lanes[v].key }]);
        let r = way::of_trip(&net, &tt, n, &doc.order, &pos, left);
        if r.ok() {
            led += 1;
            assert!(r.lanes.iter().any(|l| net.lanes[*l].key == net.lanes[v].key), "{n}: not by the waypoint");
            assert_eq!(way::gaps(&net, &r.lanes[r.stops[i].0..=r.stops[i + 1].0]), vec![], "{n}");
            if r.lanes[..=r.stops[i].0] == before.lanes[..=a] && r.lanes[r.stops[i + 1].0..] == before.lanes[b..] { rest_kept += 1 }
        } else { refused += 1 }
        tt.set_vias(n, old);
    }
    eprintln!("a waypoint: {led} led by it ({rest_kept} with all the rest of the way unchanged), {refused} without a way");
    // the tracks several trips drive: a waypoint for all of them
    let fresh = doc.timetable.clone();
    for n in typ1.iter().filter(|n| !fresh.sharers(n).is_empty()) {
        let mut two = fresh.clone();
        let (st, others) = (two.trip(n).unwrap().stations.clone(), two.sharers(n));
        let pos: Vec<Option<DVec3>> = st.iter().map(|id| at.get(id).copied()).collect();
        let was_way = way::of_trip(&net, &two, n, &doc.order, &pos, left);
        // (a path that leaves the way, late enough for the other trips to be on it)
        let on: std::collections::HashSet<usize> = was_way.lanes.iter().copied().collect();
        let mut r = was_way.clone();
        'led: for i in (0..st.len() - 1).rev() {
            for v in was_way.lanes[was_way.stops[i].0..was_way.stops[i + 1].0].iter().flat_map(|&l| net.lanes[l].next.iter().copied()).filter(|x| !on.contains(x) && !net.lanes[*x].against) {
                two.set_vias(n, vec![via::Via { after: i, stop: st[i], path: net.lanes[v].key }]);
                r = way::of_trip(&net, &two, n, &doc.order, &pos, left);
                if r.ok() { break 'led }
            }
        }
        let was = two.track(n).unwrap().entries.clone();
        let rows = |tt: &Timetable, t: &str| tt.placed[&t.to_lowercase()].iter().map(|p| p.entry).collect::<Vec<_>>();
        let before: Vec<_> = others.iter().map(|o| rows(&two, o)).collect();
        two.set_route(n, r.track(&net, &doc.order), r.links(&net, &doc.order, &st), r.placed());
        let gone = two.follow(&net, &doc.order, n, &was, left, |id| at.get(&id).copied());
        eprintln!("SHARED {n} with {others:?}: {} -> {} paths; {:?}; left behind {gone:?}; stops {before:?} -> {:?}", was.len(), two.track(n).unwrap().entries.len(), r.problems, others.iter().map(|o| rows(&two, o)).collect::<Vec<_>>());
    }
    // a stop taken out in the middle of each: the same track; and what is written is right
    let (mut kept, mut edited) = (0, 0);
    for n in &typ1 {
        let mut st = tt.trip(n).unwrap().stations.clone();
        if st.len() < 4 { continue }
        let pos = |st: &[i64]| st.iter().map(|id| at.get(id).copied()).collect::<Vec<_>>();
        let before = way::of_trip(&net, &tt, n, &doc.order, &pos(&st), left);
        if !before.ok() { continue }
        st.remove(st.len() / 2);
        tt.trip_mut(n).unwrap().stations = st.clone();
        tt.touch_route(n);
        let r = way::of_trip(&net, &tt, n, &doc.order, &pos(&st), left);
        edited += 1;
        if r.lanes == before.lanes { kept += 1 } else { eprintln!("changed by a stop less: {n} {:?}", r.problems) }
        if r.ok() {
            tt.set_route(n, r.track(&net, &doc.order), r.links(&net, &doc.order, &st), r.placed());
        }
    }
    eprintln!("a stop taken out: {kept} of {edited} keep their track");
    let _ = std::fs::remove_dir_all(&out);
}
