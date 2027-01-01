//! Waypoints that stay. The last ones here are tried on the tracks of a real map
//! (`OPENMAPPER_WAY_MAPS`: a folder with copies of it: `old` with the tracks as they were, `now`
//! with them straightened, `ramp` with the old tiles). Nothing is written to them.

use std::collections::HashMap;

use glam::DVec3;

use super::network::{Files, Network, PathKey};
use super::steer::Why;
use super::tests::{authored, one_map, road_net, stand};
use super::via::Via;
use super::*;

fn at(ids: &[i64]) -> Vec<Option<DVec3>> {
    ids.iter().map(|id| stand(*id)).collect()
}

fn way_of(net: &Network, tt: &Timetable, trip: &str) -> route::Route {
    way::of_trip(net, tt, trip, &[(0, 0)], &at(&tt.trip(trip).unwrap().stations), false)
}

fn ids(net: &Network, r: &route::Route) -> Vec<i64> {
    r.lanes.iter().map(|&l| net.lanes[l].key.id).collect()
}

/// The trip's way found again and kept, as the window does it.
fn keep(net: &Network, tt: &mut Timetable, trip: &str) {
    let r = way_of(net, tt, trip);
    assert!(r.ok(), "{:?}", r.problems);
    let st = tt.trip(trip).unwrap().stations.clone();
    let was = tt.track(trip).unwrap().entries.clone();
    tt.set_route(trip, r.track(net, &[(0, 0)]), r.links(net, &[(0, 0)], &st), r.placed());
    tt.follow(net, &[(0, 0)], trip, &was, false, stand);
}

fn path(id: i64) -> PathKey {
    PathKey { tile: (0, 0), id, path: 0 }
}

/// The files of `TTData`, all of them.
fn files(out: &std::path::Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(out.join("TTData")).unwrap().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap())).collect()
}

const ROUND: [i64; 7] = [1, 2, 11, 12, 13, 5, 6];
const STRAIGHT: [i64; 6] = [1, 2, 3, 4, 5, 6];

#[test]
fn a_waypoint_taken_out_gives_the_old_track_back() {
    let net = road_net();
    for hand in [false, true] {
        let (out, mut tt) = authored(if hand { "steer-back-hand" } else { "steer-back" });
        if hand {
            let (e, p) = (tt.track("A").unwrap().entries.clone(), tt.placed["a"].clone());
            tt.set_by_hand("A", Some((e, Vec::new(), p)));
        }
        save_to(&mut tt, &out, &[(0, 0)]).unwrap();
        let (was, text) = (files(&out), track_text(tt.track("A").unwrap()));
        let placed = tt.placed.clone();
        for v in [Via { after: 1, stop: 2, path: path(3) }, Via { after: 1, stop: 2, path: path(4) }, Via::straight(1, 2)] {
            tt.set_vias("A", vec![v]);
            keep(&net, &mut tt, "A");
            assert_eq!(ids(&net, &way_of(&net, &tt, "A")), STRAIGHT, "{hand} {v:?}");
            assert_eq!(tt.by_hand("A"), hand, "picked by hand or not, as before");
            assert!(tt.changed.contains("a.ttr"));
            tt.set_vias("A", Vec::new());
            keep(&net, &mut tt, "A");
            assert_eq!((track_text(tt.track("A").unwrap()), &tt.placed), (text.clone(), &placed));
            assert!(tt.changed.is_empty(), "nothing to write: {:?}", tt.changed);
        }
        // saved in between, with the waypoint: it is there when the map is read again, and the
        // old track comes back just so
        tt.set_vias("A", vec![Via { after: 1, stop: 2, path: path(3) }]);
        keep(&net, &mut tt, "A");
        save_to(&mut tt, &out, &[(0, 0)]).unwrap();
        assert!(out.join("TTData").join(via::FILE).is_file());
        let mut tt = Timetable::load(&out, &[(0, 0)]);
        assert_eq!((tt.vias("A").len(), tt.by_hand("A")), (1, hand));
        assert_eq!(ids(&net, &way_of(&net, &tt, "A")), STRAIGHT);
        tt.set_vias("A", Vec::new());
        keep(&net, &mut tt, "A");
        save_to(&mut tt, &out, &[(0, 0)]).unwrap();
        let now = files(&out);
        for f in ["A.ttr", "A.ttp", "B.ttp"] {
            // (all but the header, which names the program that wrote it)
            let lines = |b: &[u8]| String::from_utf8_lossy(b).lines().map(|l| l.trim().to_string()).skip_while(|l| !l.starts_with('[')).filter(|l| !l.is_empty() && !l.ends_with(':') && !l.starts_with("..") && !l.starts_with("Station") && !l.starts_with("Profile")).map(|l| l.parse::<f64>().map(|v| format!("{v}")).unwrap_or(l)).collect::<Vec<_>>();
            assert_eq!(lines(&now[f]), lines(&was[f]), "{f} {hand}");
        }
        assert!(!now.contains_key(via::FILE));
        let _ = std::fs::remove_dir_all(&out);
    }
}

#[test]
fn only_the_piece_between_the_two_stops_changes() {
    let net = road_net();
    let (out, mut tt) = authored("steer-piece");
    let old = way_of(&net, &tt, "A");
    tt.set_vias("A", vec![Via { after: 1, stop: 2, path: path(4) }]);
    let r = way_of(&net, &tt, "A");
    assert_eq!(r.lanes[..=r.stops[1].0], old.lanes[..=old.stops[1].0]);
    assert_eq!(r.lanes[r.stops[2].0..], old.lanes[old.stops[2].0..]);
    assert!(r.stops.iter().zip(&old.stops).all(|(a, b)| a.1.lane == b.1.lane && a.1.along == b.1.along));
    assert!((old.length() - r.length() - (2.0 * (50f64.powi(2) + 40f64.powi(2)).sqrt() + 100.0 - 200.0)).abs() < 1e-6);
    // found out where it belongs from the path alone, and which waypoint comes first
    let lane = |id: i64| vec![net.by_key[&path(id)][0]];
    assert_eq!(steer::place(&net, &old, &[], &lane(4)).unwrap(), steer::Place { after: 1, nth: 0 });
    // the stops taken out behind its back: it stays with the stop it follows
    tt.trip_mut("A").unwrap().stations = vec![2, 3];
    tt.touch_route("A");
    assert_eq!(ids(&net, &way_of(&net, &tt, "A")), STRAIGHT);
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn two_waypoints_are_passed_in_order() {
    // a road with two ways round it, one after the other
    let mut net = Network::default();
    let mut add = |id: i64, a: (f64, f64), b: (f64, f64)| net.add(path(id), vec![DVec3::new(a.0, a.1, 0.0), DVec3::new(b.0, b.1, 0.0)], (DVec3::new(b.0, b.1, 0.0) - DVec3::new(a.0, a.1, 0.0)).length(), 0, 0, (true, false));
    for i in 0..10 {
        add(i + 1, (i as f64 * 100.0, 0.0), ((i + 1) as f64 * 100.0, 0.0));
    }
    for (id, x) in [(20, 200.0), (30, 600.0)] {
        add(id, (x, 0.0), (x + 50.0, 40.0));
        add(id + 1, (x + 50.0, 40.0), (x + 150.0, 40.0));
        add(id + 2, (x + 150.0, 40.0), (x + 200.0, 0.0));
    }
    net.link();
    let pos = [Some(DVec3::new(50.0, -3.0, 0.0)), Some(DVec3::new(950.0, -3.0, 0.0))];
    let straight = route::find(&net, &pos, false, None);
    let lane = |id: i64| vec![net.by_key[&path(id)][0]];
    let both = [1, 2, 20, 21, 22, 5, 6, 30, 31, 32, 9, 10];
    for (a, b) in [(21, 31), (31, 21)] {
        let p = steer::place(&net, &straight, &[], &lane(a)).unwrap();
        assert_eq!(p, steer::Place { after: 0, nth: 0 });
        let one = steer::led(&net, &straight, &[(0, lane(a))]).unwrap();
        let q = steer::place(&net, &one, &[(0, lane(a))], &lane(b)).unwrap();
        assert_eq!(q.nth, usize::from(a < b), "the later one comes later, whichever was clicked first");
        let mut v = vec![(0, lane(a))];
        v.insert(q.nth, (0, lane(b)));
        assert_eq!(ids(&net, &steer::led(&net, &straight, &v).unwrap()), both);
    }
}

#[test]
fn a_piece_that_runs_the_other_way_is_named() {
    // a road whose third piece was laid the wrong way round, and a long way round it
    let mut net = Network::default();
    let mut add = |id: i64, pts: &[(f64, f64)]| {
        let p: Vec<DVec3> = pts.iter().map(|p| DVec3::new(p.0, p.1, 0.0)).collect();
        let n = p.windows(2).map(|w| (w[1] - w[0]).length()).sum();
        net.add(path(id), p, n, 0, 0, (true, false));
    };
    add(1, &[(0.0, 0.0), (100.0, 0.0)]);
    add(2, &[(100.0, 0.0), (200.0, 0.0)]);
    add(3, &[(300.0, 0.0), (200.0, 0.0)]);
    add(4, &[(300.0, 0.0), (400.0, 0.0)]);
    add(5, &[(400.0, 0.0), (500.0, 0.0)]);
    add(9, &[(200.0, 0.0), (220.0, 4.0), (230.0, 400.0), (270.0, 400.0), (280.0, 4.0), (300.0, 0.0)]);
    // a road that ends 2 m before one that goes on
    add(21, &[(0.0, 900.0), (100.0, 900.0)]);
    add(22, &[(102.0, 900.0), (200.0, 900.0)]);
    net.link();
    let pos = |x: f64, y: f64| Some(DVec3::new(x, y - 3.0, 0.0));
    let r = route::find(&net, &[pos(50.0, 0.0), pos(450.0, 0.0)], false, None);
    assert!(r.ok(), "{:?}", r.problems);
    let id = |w: &Why| w.lanes().iter().map(|&l| net.lanes[l].key.id).collect::<Vec<_>>();
    // it is never driven, and clicked or straightened over it is said why not
    let (a, b) = (r.stops[0].1, r.stops[1].1);
    let r = steer::led(&net, &r, &[(0, Vec::new())]).unwrap();
    assert_eq!(ids(&net, &r), [1, 2, 9, 4, 5]);
    let (why, less) = steer::hindrance(&net, &a, &b, &[], r.legs[0]).unwrap();
    assert_eq!((id(&why), matches!(why, Why::WrongWay(_))), (vec![3], true));
    assert!(less > 500.0, "{less}");
    let why = steer::place(&net, &r, &[], &net.by_key[&path(3)]).unwrap_err();
    assert_eq!((id(&why), matches!(why, Why::WrongWay(_))), (vec![3], true), "{why:?}");
    // two that do not join
    let on = |id: i64, along: f64| route::StopOn { lane: net.by_key[&path(id)].iter().copied().find(|&l| !net.lanes[l].against).unwrap(), along, off: 3.0, right: true };
    let Err(Why::Apart(x, y, m)) = steer::stretch(&net, &on(21, 50.0), &on(22, 50.0), &[], &[]) else { panic!() };
    assert_eq!((net.lanes[x].key.id, net.lanes[y].key.id), (21, 22));
    assert!((m - 2.0).abs() < 1e-6);
    // nothing at all
    assert_eq!(steer::stretch(&net, &on(22, 50.0), &on(1, 50.0), &[], &[]), Err(Why::NoRoad));
}

#[test]
fn waypoints_of_a_shared_track_go_for_all_or_for_a_copy() {
    let net = road_net();
    let (out, mut tt) = authored("steer-shared");
    save_to(&mut tt, &out, &[(0, 0)]).unwrap();
    let placed = tt.placed.clone();
    // for all, and back: the other trip's stops lie where they did
    tt.set_vias("A", vec![Via { after: 1, stop: 2, path: path(3) }]);
    keep(&net, &mut tt, "A");
    assert_ne!(tt.placed["b"], placed["b"]);
    tt.set_vias("A", Vec::new());
    keep(&net, &mut tt, "A");
    assert_eq!(tt.placed, placed);
    assert!(tt.changed.is_empty(), "{:?}", tt.changed);
    // for a copy: the shared one is left alone, and the copy gets its old way back
    tt.set_vias("A", vec![Via { after: 1, stop: 2, path: path(3) }]);
    tt.copy_track("A", "A own").unwrap();
    keep(&net, &mut tt, "A");
    assert_eq!((ids(&net, &way_of(&net, &tt, "A")), ids(&net, &way_of(&net, &tt, "B"))), (STRAIGHT.to_vec(), ROUND.to_vec()));
    tt.set_vias("A", Vec::new());
    keep(&net, &mut tt, "A");
    assert_eq!((tt.track_of("A"), ids(&net, &way_of(&net, &tt, "A"))), ("A own", ROUND.to_vec()));
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn the_detours_of_a_trip_are_listed() {
    let net = road_net();
    let (out, mut tt) = authored("steer-detours");
    tt.trips.retain(|t| t.name == "A");
    let r = way_of(&net, &tt, "A");
    let mut known = HashMap::new();
    let d = steer::detours(&net, "A", &r, &[1, 2, 3], &mut known);
    // (28 m is not worth a word)
    assert!(d.is_empty(), "{d:?}");
    let mut long = road_net();
    for l in long.lanes.iter_mut().filter(|l| l.key.id == 12) {
        l.pts = vec![l.pts[0], DVec3::new(300.0, 140.0, 0.0), l.pts[1]];
        l.along = vec![0.0, 111.8, 223.6];
    }
    let d = steer::detours(&long, "A", &way_of(&long, &tt, "A"), &[1, 2, 3], &mut HashMap::new());
    assert_eq!(d.iter().map(|d| (d.trip.as_str(), d.after, d.from, d.to)).collect::<Vec<_>>(), [("A", 1, 2, 3)]);
    assert!((d[0].could - 300.0).abs() < 1e-6 && d[0].now > 440.0);
    let _ = std::fs::remove_dir_all(&out);
}

// --- a real map ---

struct Real {
    doc: Document,
    net: Network,
    at: HashMap<i64, DVec3>,
}

fn real(which: &str) -> Option<Real> {
    let cfg = std::path::PathBuf::from(std::env::var_os("OPENMAPPER_WAY_MAPS")?).join(which).join("global.cfg");
    let omsi = crate::install::find_omsi_root(&crate::install::Prefs::default())?;
    let roots = crate::install::Roots { content: omsi.clone(), omsi: omsi.clone() };
    let doc = Document::load_in_place(&roots, &cfg).unwrap();
    let net = Network::build(&doc, &mut Files::new(vec![omsi]));
    let at = net.stops.iter().map(|s| (s.1, s.2)).collect();
    Some(Real { doc, net, at })
}

impl Real {
    fn at(&self, tt: &Timetable, trip: &str) -> Vec<Option<DVec3>> {
        tt.trip(trip).unwrap().stations.iter().map(|id| self.at.get(id).copied()).collect()
    }

    fn way(&self, tt: &Timetable, trip: &str) -> route::Route {
        way::of_trip(&self.net, tt, trip, &self.doc.order, &self.at(tt, trip), self.doc.global.left_hand_traffic)
    }

    /// The way found again and kept, as the window does it.
    fn keep(&self, tt: &mut Timetable, trip: &str) -> route::Route {
        let r = self.way(tt, trip);
        assert!(r.ok(), "{trip}: {:?}", r.problems);
        let st = tt.trip(trip).unwrap().stations.clone();
        let was = tt.track(trip).unwrap().entries.clone();
        tt.set_route(trip, r.track(&self.net, &self.doc.order), r.links(&self.net, &self.doc.order, &st), r.placed());
        tt.follow(&self.net, &self.doc.order, trip, &was, self.doc.global.left_hand_traffic, |id| self.at.get(&id).copied());
        r
    }

    fn name(&self, l: usize) -> String {
        format!("{}/{}", self.net.lanes[l].key.id, self.net.lanes[l].key.path)
    }

    /// A click on lane `l` of trip `trip`'s way `r`.
    fn click(&self, tt: &mut Timetable, trip: &str, r: &route::Route, l: usize) -> Result<steer::Place, Why> {
        let key = self.net.lanes[l].key;
        let p = steer::place(&self.net, r, &[], &self.net.by_key[&key])?;
        let stop = tt.trip(trip).unwrap().stations[p.after];
        tt.set_vias(trip, vec![Via { after: p.after, stop, path: key }]);
        Ok(p)
    }
}

#[test]
#[ignore]
fn one_click_on_the_straight_way_of_the_real_tracks() {
    let _one = one_map();
    let Some(m) = real("old") else { return };
    let now = Timetable::load(&std::path::PathBuf::from(std::env::var_os("OPENMAPPER_WAY_MAPS").unwrap()).join("now"), &m.doc.order);
    let mut tt = m.doc.timetable.clone();
    for t in ["N54-01", "50-01", "55-01", "B1M-02"] {
        let old = m.way(&tt, t);
        let text = track_text(tt.track(t).unwrap());
        let new = way::lanes_of_track(&m.net, &now.track(t).unwrap().entries, &m.doc.order).into_iter().collect::<Option<Vec<usize>>>().unwrap();
        let whole = |lanes: &[usize]| way::metres(&m.net, lanes, 0.0, 0.0);
        let want = whole(&old.lanes) - whole(&new);
        // (a lane the straightened track leaves at its start for the one beside it is not driven
        // there: a bus over it has to go another way)
        let straight: Vec<usize> = new.iter().enumerate().filter(|(k, l)| !old.lanes.contains(l) && new.get(k + 1).is_none_or(|n| !way::beside(&m.net, **l, *n))).map(|x| *x.1).collect();
        let listed = new.iter().filter(|l| !old.lanes.contains(l)).count() - straight.len();
        let breaks = way::gaps(&m.net, &old.lanes).len();
        let mut saved: std::collections::BTreeMap<i64, Vec<String>> = Default::default();
        for &l in &straight {
            let p = match m.click(&mut tt, t, &old, l) {
                Ok(p) => p,
                Err(w) => {
                    saved.entry(i64::MIN).or_default().push(format!("{} {w:?}", m.name(l)));
                    continue;
                }
            };
            let r = m.keep(&mut tt, t);
            assert!(r.lanes.iter().any(|&x| x == l) || m.net.lanes[l].next.is_empty(), "{t}: {} is not driven", m.name(l));
            let same = r.stops.len() == old.stops.len() && r.stops.iter().zip(&old.stops).all(|(a, b)| a.1.lane == b.1.lane);
            assert!(same, "{t} {}: a stop lost", m.name(l));
            assert_eq!(r.lanes[..=r.stops[p.after].0], old.lanes[..=old.stops[p.after].0], "{t} before it");
            assert_eq!(r.lanes[r.stops[p.after + 1].0..], old.lanes[old.stops[p.after + 1].0..], "{t} after it");
            assert!(way::gaps(&m.net, &r.lanes).len() <= breaks, "{t} {}: a joint broken", m.name(l));
            assert!(r.lanes[r.stops[p.after].0..r.stops[p.after + 1].0].iter().skip(1).all(|&x| !m.net.lanes[x].against));
            saved.entry((old.length() - r.length()).round() as i64).or_default().push(format!("{}@{}", m.name(l), p.after));
            // taken out again
            tt.set_vias(t, Vec::new());
            m.keep(&mut tt, t);
            assert_eq!(track_text(tt.track(t).unwrap()), text, "{t}");
            assert!(!tt.changed.contains(&key(&format!("{t}.ttr"))), "{t}: not to be written");
        }
        let n: usize = saved.iter().filter(|(d, _)| (**d as f64 - want).abs() <= 8.0).map(|x| x.1.len()).sum();
        eprintln!("{t}: {n} of {} clicks save about {want:.0} m, what the straightened track saves ({listed} more lanes are listed in it but not driven); {}", straight.len(), saved.iter().map(|(d, v)| format!("{d} m: {} ({})", v.len(), v.iter().take(6).cloned().collect::<Vec<_>>().join(" "))).collect::<Vec<_>>().join("; "));
        assert_eq!(n, straight.len(), "{t}");
    }
}

#[test]
#[ignore]
fn the_piece_that_lost_stops_and_two_waypoints_on_the_real_tracks() {
    let _one = one_map();
    let Some(m) = real("old") else { return };
    let mut tt = m.doc.timetable.clone();
    let old = m.way(&tt, "55-01");
    for (id, path) in [(51883, 2), (51882, 2), (51882, 9)] {
        let Some(&l) = m.net.by_key.iter().find(|(k, _)| k.id == id && k.path == path).and_then(|(_, l)| l.iter().find(|l| !m.net.lanes[**l].against)) else { panic!("{id}/{path} is not on the map") };
        let p = m.click(&mut tt, "55-01", &old, l);
        let Ok(p) = p else {
            eprintln!("55-01 {id}/{path}: {p:?}");
            continue;
        };
        let r = m.keep(&mut tt, "55-01");
        assert!(r.stops.len() == 10 && r.stops.iter().zip(&old.stops).all(|(a, b)| a.1.lane == b.1.lane));
        eprintln!("55-01 {id}/{path}: after stop {}, {:.0} -> {:.0} m, 10 stops", p.after, old.length(), r.length());
        tt.set_vias("55-01", Vec::new());
        m.keep(&mut tt, "55-01");
    }
    // two waypoints between the same stops, clicked in either order
    let now = Timetable::load(&std::path::PathBuf::from(std::env::var_os("OPENMAPPER_WAY_MAPS").unwrap()).join("now"), &m.doc.order);
    let new = way::lanes_of_track(&m.net, &now.track("55-01").unwrap().entries, &m.doc.order).into_iter().collect::<Option<Vec<usize>>>().unwrap();
    let straight: Vec<usize> = new.iter().copied().filter(|l| !old.lanes.contains(l)).collect();
    let (x, y) = (straight[straight.len() / 4], straight[straight.len() * 3 / 4]);
    let key = |l: usize| m.net.lanes[l].key;
    for (a, b) in [(x, y), (y, x)] {
        m.click(&mut tt, "55-01", &old, a).unwrap();
        let one = m.way(&tt, "55-01");
        let v = tt.vias("55-01");
        // (the second is on the way by now: put in all the same, as if it were not)
        let place = steer::place(&m.net, &old, &[(v[0].after, m.net.by_key[&key(a)].clone())], &m.net.by_key[&key(b)]).unwrap();
        let mut two = v.clone();
        two.insert(place.nth, Via { path: key(b), ..v[0] });
        tt.set_vias("55-01", two);
        let r = m.keep(&mut tt, "55-01");
        let k = |l: usize| r.lanes.iter().position(|&q| q == l).unwrap();
        assert!(k(x) < k(y));
        eprintln!("55-01 {} and {}: both driven, in order; {:.0} m with one, {:.0} m with both", m.name(a), m.name(b), one.length(), r.length());
        tt.set_vias("55-01", Vec::new());
        m.keep(&mut tt, "55-01");
    }
}

#[test]
#[ignore]
fn the_ramp_laid_the_wrong_way_is_named() {
    let _one = one_map();
    let Some(m) = real("ramp") else { return };
    let mut tt = m.doc.timetable.clone();
    let old = m.way(&tt, "B1-02");
    eprintln!("B1-02: ok {} {:?}, against after stops {:?}", old.ok(), old.problems, old.against);
    let mut named = std::collections::BTreeSet::new();
    for id in [101548, 101558] {
        for (k, lanes) in m.net.by_key.iter().filter(|(k, _)| k.id == id) {
            let w = steer::place(&m.net, &old, &[], lanes);
            let on = lanes.iter().any(|l| old.lanes.contains(l));
            eprintln!("  click on {}/{} (on the way: {on}): {:?}", k.id, k.path, w.as_ref().map_err(|w| (w, w.lanes().iter().map(|&l| m.name(l)).collect::<Vec<_>>())));
        }
    }
    for i in 0..old.stops.len() - 1 {
        let (a, b) = (old.stops[i].1, old.stops[i + 1].1);
        let now = way::metres(&m.net, &old.lanes[old.stops[i].0..=old.stops[i + 1].0], a.along, b.along);
        let ids: Vec<i64> = old.lanes[old.stops[i].0..=old.stops[i + 1].0].iter().map(|&l| m.net.lanes[l].key.id).collect();
        if !ids.contains(&101548) && !ids.contains(&101558) && !old.against.contains(&i) {
            continue;
        }
        let st = tt.trip("B1-02").unwrap().stations[i];
        tt.set_vias("B1-02", vec![Via::straight(i, st)]);
        let led = way::of_trip(&m.net, &tt, "B1-02", &m.doc.order, &m.at(&tt, "B1-02"), m.doc.global.left_hand_traffic);
        let metres = led.legs.get(i).copied().unwrap_or(0.0);
        let h = steer::hindrance(&m.net, &a, &b, &[], metres);
        eprintln!("  straightened after stop {i}: ok {} {now:.0} -> {metres:.0} m, against {:?}; {:?}", led.ok(), led.against, h.as_ref().map(|(w, d)| (w.lanes().iter().map(|&l| m.name(l)).collect::<Vec<_>>(), d.round())));
        if let Some((Why::WrongWay(l), _)) = h {
            named.extend(l.iter().map(|&l| m.net.lanes[l].key.id));
        }
        tt.set_vias("B1-02", Vec::new());
    }
    assert!(named.contains(&101548) && named.contains(&101558), "{named:?}");
}

#[test]
#[ignore]
fn the_detours_of_the_real_map() {
    let _one = one_map();
    for which in ["old", "now"] {
        let Some(m) = real(which) else { return };
        let tt = &m.doc.timetable;
        let t0 = std::time::Instant::now();
        let mut known = HashMap::new();
        let mut all = Vec::new();
        for t in &tt.trips {
            if t.stations.len() >= 2 {
                all.extend(steer::detours(&m.net, &t.name, &m.way(tt, &t.name), &t.stations, &mut known));
            }
        }
        all.sort_by(|a, b| (b.now - b.could).total_cmp(&(a.now - a.could)));
        eprintln!("{which}: {} detours on {} trips, {:.1} s", all.len(), tt.trips.len(), t0.elapsed().as_secs_f64());
        for d in all.iter().take(30) {
            eprintln!("  {} {} -> {}: {:.0} m, could be {:.0} ({:.0} less)", d.trip, tt.stop_name(d.from).unwrap_or("?"), tt.stop_name(d.to).unwrap_or("?"), d.now, d.could, d.now - d.could);
        }
    }
}
