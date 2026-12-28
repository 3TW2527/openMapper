//! OMSI classic in the view, on a flat map with no installation.

use super::*;
use crate::classic::Tab;
use crate::selection::tests::{add_object, add_spline, flat_map};

fn no_assets() -> Assets {
    Assets::new(std::env::temp_dir().join("openmapper-no-omsi"), std::env::temp_dir().join("openmapper-no-content"))
}

/// The mode on, `tab` open, on a map of two tiles with an object and a road.
fn classic(tab: Tab) -> (Editor, Assets, Library) {
    let mut doc = flat_map(2);
    add_object(&mut doc, (0, 0), 1, 50.0, 50.0);
    add_spline(&mut doc, (0, 0), 2, 100.0, 100.0, 0.0, 30.0, 0, 0);
    let mut ed = Editor::default();
    ed.open(doc);
    ed.apply_snap_settings(crate::classic::quiet_switches());
    ed.classic.on = true;
    ed.classic_open(tab);
    (ed, no_assets(), Library::default())
}

fn point(ed: &mut Editor, assets: &mut Assets, lib: &Library, x: f64, y: f64) {
    ed.cursor = Some(DVec3::new(x, y, 0.0));
    ed.classic_tick(assets, lib);
}

fn objects(ed: &Editor) -> usize {
    ed.doc.as_ref().unwrap().tiles.values().map(|t| t.tile.objects.len()).sum()
}

fn splines(ed: &Editor) -> usize {
    ed.doc.as_ref().unwrap().tiles.values().map(|t| t.tile.splines.iter().filter(|s| !s.deleted).count()).sum()
}

#[test]
fn each_tab_takes_only_its_own_kind() {
    let (o, s) = (Sel::Object((0, 0), 1), Sel::Spline((0, 0), 2));
    let (mut ed, ..) = classic(Tab::Objects);
    assert!(!ed.passes_by(o) && ed.passes_by(s));
    ed.classic_open(Tab::Splines);
    assert!(ed.passes_by(o) && !ed.passes_by(s));
    ed.classic_open(Tab::TracksTrips);
    assert!(!ed.passes_by(o) && !ed.passes_by(s));
    // (openMapper's own layout: either, as before)
    ed.classic.tab = Tab::Objects;
    ed.classic.on = false;
    assert!(!ed.passes_by(o) && !ed.passes_by(s));
}

#[test]
fn a_type_is_remembered_after_the_thing_is_let_go() {
    let (mut ed, mut a, lib) = classic(Tab::Objects);
    ed.select(Some(Sel::Object((0, 0), 1)));
    ed.classic_tick(&mut a, &lib);
    ed.select(None);
    ed.classic_tick(&mut a, &lib);
    assert_eq!(ed.object_type.as_deref(), Some("Sceneryobjects\\x.sco"));
}

#[test]
fn a_new_object_follows_the_mouse_and_stays_selected() {
    let (mut ed, mut a, lib) = classic(Tab::Objects);
    ed.select(Some(Sel::Object((0, 0), 1)));
    point(&mut ed, &mut a, &lib, 60.0, 60.0);
    assert!(ed.classic_new(&lib));
    assert_eq!(objects(&ed), 2);
    // (over to the next tile)
    let x = tile_size() + 20.0;
    point(&mut ed, &mut a, &lib, x, 70.0);
    assert!(ed.classic_drop());
    let Some(Sel::Object(k, id)) = ed.selected else { panic!("nothing selected") };
    assert_eq!(k, (1, 0));
    assert_ne!(id, 1);
    let o = ed.doc.as_ref().unwrap().object(k, id).unwrap();
    assert!((o.pos[0] - 20.0).abs() < 1e-6 && (o.pos[1] - 70.0).abs() < 1e-6, "{:?}", o.pos);
    // (made and placed: one step)
    ed.undo();
    assert_eq!(objects(&ed), 1);
    ed.redo();
    assert_eq!(objects(&ed), 2);
    assert!(ed.doc.as_ref().unwrap().object(k, id).is_some());
}

/// An object that was given everything an object can be given, and something hanging on it.
fn dressed() -> (Editor, Assets, Library) {
    let (mut ed, a, lib) = classic(Tab::Objects);
    let t = ed.doc.as_mut().unwrap().tiles.get_mut(&(0, 0)).unwrap();
    let o = t.tile.objects.iter_mut().find(|o| o.id == 1).unwrap();
    o.rot = [30.0, 5.0, -3.0];
    o.pos[2] = 1.5;
    o.extra = vec!["Main Street".into(), "7".into()];
    o.flag = 2;
    o.var_parent = Some(2);
    t.tile.attach_objects.push(MapObject { file: "sign.sco".into(), id: 6, parent_id: Some(1), rot: [15.0, 0.0, 0.0], ..Default::default() });
    t.detail.insert(1, 2);
    t.detail.insert(6, 1);
    (ed, a, lib)
}

#[test]
fn n_on_a_selected_object_clones_all_it_has() {
    let (mut ed, mut a, lib) = dressed();
    ed.select(Some(Sel::Object((0, 0), 1)));
    let x = tile_size() + 20.0;
    // (the clone stays selected, so another N clones the clone)
    for n in 1..=2 {
        point(&mut ed, &mut a, &lib, 60.0, 60.0);
        ed.classic_new(&lib);
        point(&mut ed, &mut a, &lib, x, 70.0);
        ed.classic_drop();
        let Some(Sel::Object(k, id)) = ed.selected else { panic!("nothing selected") };
        let d = ed.doc.as_ref().unwrap();
        let (was, o) = (d.object((0, 0), 1).unwrap(), d.object(k, id).unwrap());
        assert_eq!((k, o.pos), ((1, 0), [20.0, 70.0, 1.5]));
        assert_eq!((o.rot, &o.extra, o.flag, o.var_parent), (was.rot, &was.extra, was.flag, was.var_parent));
        assert_eq!(crate::detail::of(d, id), 2);
        let sign = d.tiles[&k].tile.attach_objects.iter().find(|s| s.parent_id == Some(id)).expect("its sign came along");
        assert_eq!((sign.rot[0], crate::detail::of(d, sign.id)), (15.0, 1));
        assert_eq!(objects(&ed), 1 + n);
    }
    ed.undo();
    ed.undo();
    assert_eq!((objects(&ed), crate::detail::of_map(ed.doc.as_ref().unwrap()).len()), (1, 2));
}

#[test]
fn n_after_letting_go_makes_a_plain_new_one() {
    let (mut ed, mut a, lib) = dressed();
    ed.select(Some(Sel::Object((0, 0), 1)));
    ed.classic_tick(&mut a, &lib);
    ed.select(None);
    point(&mut ed, &mut a, &lib, 60.0, 60.0);
    ed.classic_new(&lib);
    point(&mut ed, &mut a, &lib, 70.0, 60.0);
    ed.classic_drop();
    let Some(Sel::Object(k, id)) = ed.selected else { panic!("nothing selected") };
    let d = ed.doc.as_ref().unwrap();
    let o = d.object(k, id).unwrap();
    assert_eq!((o.file.as_str(), o.pos, o.rot), ("Sceneryobjects\\x.sco", [70.0, 60.0, 0.0], [0.0; 3]));
    assert!(o.extra.is_empty() && o.var_parent.is_none());
    assert_eq!(crate::detail::of(d, id), 0);
    assert_eq!(d.tiles[&k].tile.attach_objects.len(), 1);
}

#[test]
fn esc_leaves_nothing_of_a_clone() {
    let (mut ed, mut a, lib) = dressed();
    ed.select(Some(Sel::Object((0, 0), 1)));
    point(&mut ed, &mut a, &lib, 60.0, 60.0);
    ed.classic_new(&lib);
    point(&mut ed, &mut a, &lib, 70.0, 60.0);
    assert!(ed.classic_cancel());
    let d = ed.doc.as_ref().unwrap();
    assert_eq!((objects(&ed), d.tiles[&(0, 0)].tile.attach_objects.len(), crate::detail::of_map(d).len()), (1, 1, 2));
}

#[test]
fn another_type_chosen_or_random_is_not_a_clone() {
    for random in [false, true] {
        let (mut ed, mut a, lib) = dressed();
        ed.select(Some(Sel::Object((0, 0), 1)));
        point(&mut ed, &mut a, &lib, 60.0, 60.0);
        ed.classic.options.random = random;
        if !random {
            ed.object_type = Some("Sceneryobjects\\y.sco".into());
        }
        ed.classic_new(&lib);
        let Some(Sel::Object(k, id)) = ed.selected else { panic!("nothing selected") };
        let o = ed.doc.as_ref().unwrap().object(k, id).unwrap();
        assert!(o.extra.is_empty() && o.file.ends_with(if random { "x.sco" } else { "y.sco" }));
    }
}

/// An object hanging on another is cloned as a free one, turned as it is seen.
#[test]
fn a_hanging_object_is_cloned_free() {
    let (mut ed, mut a, lib) = dressed();
    ed.select(Some(Sel::Object((0, 0), 6)));
    point(&mut ed, &mut a, &lib, 60.0, 60.0);
    ed.classic_new(&lib);
    point(&mut ed, &mut a, &lib, 70.0, 60.0);
    ed.classic_drop();
    let Some(Sel::Object(k, id)) = ed.selected else { panic!("nothing selected") };
    let o = ed.doc.as_ref().unwrap().object(k, id).expect("a free object");
    assert_eq!((o.file.as_str(), o.rot[0], o.parent_id), ("sign.sco", 45.0, None));
}

#[test]
fn esc_leaves_nothing_of_a_new_object() {
    let (mut ed, mut a, lib) = classic(Tab::Objects);
    ed.object_type = Some("Sceneryobjects\\x.sco".into());
    point(&mut ed, &mut a, &lib, 60.0, 60.0);
    ed.classic_new(&lib);
    point(&mut ed, &mut a, &lib, 70.0, 60.0);
    assert!(ed.classic_cancel());
    assert_eq!(objects(&ed), 1);
    ed.redo();
    assert_eq!(objects(&ed), 1, "nothing to redo");
    assert!(!ed.history.is_open());
}

#[test]
fn n_on_a_spline_carries_it_on_at_its_own_length() {
    let (mut ed, mut a, lib) = classic(Tab::Splines);
    ed.select(Some(Sel::Spline((0, 0), 2)));
    ed.classic_tick(&mut a, &lib);
    ed.classic_new(&lib);
    assert!(!ed.classic_holding());
    let d = ed.doc.as_ref().unwrap();
    let Some(Sel::Spline(k, id)) = ed.selected else { panic!("nothing selected") };
    let s = d.spline(k, id).unwrap();
    assert_eq!((s.length, s.prev_id), (30.0, 2));
}

/// Click a spline, let it go, N, Ctrl by its end, click: the clone goes on from it.
#[test]
fn a_cloned_spline_docks_with_ctrl() {
    let (mut ed, mut a, lib) = classic(Tab::Splines);
    ed.select(Some(Sel::Spline((0, 0), 2)));
    ed.classic_tick(&mut a, &lib);
    ed.select(None);
    point(&mut ed, &mut a, &lib, 150.0, 40.0);
    ed.classic_new(&lib);
    assert!(ed.classic_holding());
    point(&mut ed, &mut a, &lib, 103.0, 132.0);
    {
        let Some(Sel::Spline(k, id)) = ed.selected else { panic!() };
        let s = ed.doc.as_ref().unwrap().spline(k, id).unwrap();
        assert_eq!((s.pos[0], s.pos[1]), (103.0, 132.0), "free without Ctrl");
    }
    ed.ctrl_held = true;
    point(&mut ed, &mut a, &lib, 103.0, 132.0);
    // (Ctrl let go of before the click: docked all the same)
    ed.ctrl_held = false;
    point(&mut ed, &mut a, &lib, 102.8, 132.1);
    ed.classic_drop();
    assert_eq!(splines(&ed), 2);
    let Some(Sel::Spline(k, id)) = ed.selected else { panic!("nothing selected") };
    let d = ed.doc.as_ref().unwrap();
    let s = d.spline(k, id).unwrap();
    assert!((s.pos[0] - 100.0).abs() < 1e-6 && (s.pos[1] - 130.0).abs() < 1e-6, "{:?}", s.pos);
    assert_eq!((s.prev_id, s.length), (2, 30.0));
    assert_eq!(d.spline((0, 0), 2).unwrap().next_id, id);
}

/// F9: the clone's end goes to the start of a curve, and it runs into it.
#[test]
fn f9_docks_the_other_end() {
    let (mut ed, mut a, lib) = classic(Tab::Splines);
    ed.road_type = Some("Splines\\road.sli".into());
    ed.classic.shape = crate::classic::Shape { length: 25.0, radius: 40.0, heading: 70.0, mirror: false };
    ed.classic.flip = true;
    ed.ctrl_held = true;
    point(&mut ed, &mut a, &lib, 101.0, 98.0);
    ed.classic_new(&lib);
    point(&mut ed, &mut a, &lib, 101.0, 98.0);
    ed.classic_drop();
    let Some(Sel::Spline(k, id)) = ed.selected else { panic!("nothing selected") };
    let d = ed.doc.as_ref().unwrap();
    let s = d.spline(k, id).unwrap();
    let c = omsi_geometry::SplineCurve::from_map(s, tile_origin(k));
    assert!((c.end_point() - DVec3::new(100.0, 100.0, 0.0)).length() < 1e-6, "{:?}", c.end_point());
    assert!(roads::signed_deg(c.heading_at(s.length)).abs() < 1e-6);
    assert_eq!((s.next_id, d.spline((0, 0), 2).unwrap().prev_id), (2, id));
}

#[test]
fn a_right_click_neither_selects_nor_takes_a_tile_away() {
    let (mut ed, ..) = classic(Tab::Tile);
    ed.hover_tile = Some((1, 0));
    assert!(ed.classic_right_click(), "the view goes there");
    assert_eq!(ed.doc.as_ref().unwrap().tiles.len(), 2);
    ed.classic_open(Tab::Objects);
    ed.hover = Some(Sel::Object((0, 0), 1));
    assert!(ed.classic_right_click());
    assert_eq!(ed.selected, None);
}

#[test]
fn another_type_in_the_list_changes_what_is_selected() {
    let (mut ed, ..) = classic(Tab::Objects);
    ed.select(Some(Sel::Object((0, 0), 1)));
    ed.classic_choose(crate::library::Kind::Object, "Sceneryobjects/y.sco");
    assert_eq!(ed.doc.as_ref().unwrap().object((0, 0), 1).unwrap().file, "Sceneryobjects\\y.sco");
    ed.select(None);
    ed.classic_choose(crate::library::Kind::Object, "Sceneryobjects\\z.sco");
    assert_eq!(ed.doc.as_ref().unwrap().object((0, 0), 1).unwrap().file, "Sceneryobjects\\y.sco");
    assert_eq!(ed.object_type.as_deref(), Some("Sceneryobjects\\z.sco"));
}

// ---------------------------------------------------------------------- the tabs' numbers

use super::classic_edit::{bend_angle, ObjectField, SplineField};
use crate::classic::{Pick, Priority};

fn spline_of(ed: &Editor, id: i64) -> MapSpline {
    ed.doc.as_ref().unwrap().find_spline(id).unwrap().1.clone()
}

fn end_at(ed: &Editor, id: i64, at_end: bool) -> DVec3 {
    let (k, _) = ed.doc.as_ref().unwrap().find_spline(id).unwrap();
    ed.end_pose(k, id, at_end).unwrap().0
}

/// Click on `s` at `at`, as a button of the panel waits for it.
fn click(ed: &mut Editor, assets: &mut Assets, s: Sel, at: DVec3) {
    ed.hover = Some(s);
    ed.cursor = Some(at);
    assert!(ed.classic_press(assets));
}

#[test]
fn an_objects_numbers_are_its_files() {
    let (mut ed, ..) = classic(Tab::Objects);
    let k = (0, 0);
    ed.select(Some(Sel::Object(k, 1)));
    for (f, v) in [(ObjectField::X, 61.5), (ObjectField::Y, 42.0), (ObjectField::Z, 3.25), (ObjectField::Rot, 90.0), (ObjectField::Pitch, 5.0), (ObjectField::Bank, -7.0)] {
        ed.classic_set_object(k, 1, f, v);
    }
    let o = ed.doc.as_ref().unwrap().object(k, 1).unwrap();
    assert!((o.pos[0] - 61.5).abs() < 1e-9 && (o.pos[1] - 42.0).abs() < 1e-9 && o.pos[2] == 3.25);
    assert_eq!(o.rot, [90.0, 5.0, -7.0]);
}

#[test]
fn a_splines_height_and_turn_take_what_follows_along() {
    let (mut ed, ..) = classic(Tab::Splines);
    let k = (0, 0);
    ed.history.begin("x");
    add_spline(ed.doc.as_mut().unwrap(), k, 3, 100.0, 130.0, 0.0, 20.0, 2, 0);
    ed.doc.as_mut().unwrap().tiles.get_mut(&k).unwrap().tile.splines.iter_mut().find(|s| s.id == 2).unwrap().next_id = 3;
    ed.history.commit();
    ed.select(Some(Sel::Spline(k, 2)));
    ed.classic_set_spline(k, 2, SplineField::Rot, 90.0);
    assert!((end_at(&ed, 2, false) - DVec3::new(100.0, 100.0, 0.0)).length() < 1e-6);
    assert!((end_at(&ed, 2, true) - DVec3::new(130.0, 100.0, 0.0)).length() < 1e-6);
    assert!((end_at(&ed, 3, false) - end_at(&ed, 2, true)).length() < 1e-6);
    ed.classic_set_spline(k, 2, SplineField::Z, 4.0);
    assert!((end_at(&ed, 2, false).z - 4.0).abs() < 1e-6 && (end_at(&ed, 2, true).z - 4.0).abs() < 1e-6, "{:?}", end_at(&ed, 2, true));
    ed.classic_set_spline(k, 2, SplineField::DeltaH, 1.5);
    assert!((end_at(&ed, 2, true).z - 5.5).abs() < 1e-6);
    assert!((end_at(&ed, 3, false).z - 5.5).abs() < 1e-6);
}

#[test]
fn an_angle_bends_a_straight_and_lengthens_a_bend() {
    let (mut ed, ..) = classic(Tab::Splines);
    ed.classic_set_spline((0, 0), 2, SplineField::Angle, -90.0);
    let (_, _, len, r) = ed.shape_request.take().unwrap();
    assert_eq!(len, 30.0);
    assert!((bend_angle(&MapSpline { length: len, radius: r, ..Default::default() }) + 90.0).abs() < 1e-9);
    ed.doc.as_mut().unwrap().tiles.get_mut(&(0, 0)).unwrap().tile.splines[0].radius = 100.0;
    ed.classic_set_spline((0, 0), 2, SplineField::Angle, 45.0);
    let (_, _, len, r) = ed.shape_request.take().unwrap();
    assert!((len - 78.539816).abs() < 1e-5 && r == 100.0);
}

#[test]
fn a_new_parent_is_gone_on_from_and_linked() {
    let (mut ed, mut a, _) = classic(Tab::Splines);
    let k = (0, 0);
    add_spline(ed.doc.as_mut().unwrap(), k, 3, 200.0, 40.0, 45.0, 20.0, 0, 0);
    ed.select(Some(Sel::Spline(k, 3)));
    ed.classic_arm(Pick::NewParent);
    click(&mut ed, &mut a, Sel::Spline(k, 2), DVec3::new(100.0, 128.0, 0.0));
    assert!((end_at(&ed, 3, false) - end_at(&ed, 2, true)).length() < 1e-6);
    assert_eq!((spline_of(&ed, 3).prev_id, spline_of(&ed, 2).next_id), (2, 3));
    // (and one step takes all of it back)
    ed.undo();
    assert_eq!((spline_of(&ed, 3).prev_id, spline_of(&ed, 2).next_id), (0, 0));
    assert_eq!(spline_of(&ed, 3).heading, 45.0);
}

#[test]
fn complete_to_keeps_to_the_widest_radius() {
    let (mut ed, mut a, _) = classic(Tab::Splines);
    let k = (0, 0);
    add_spline(ed.doc.as_mut().unwrap(), k, 3, 200.0, 220.0, 90.0, 20.0, 0, 0);
    ed.classic.options.max_radius = 40.0;
    ed.select(Some(Sel::Spline(k, 2)));
    ed.classic_arm(Pick::CompleteTo);
    click(&mut ed, &mut a, Sel::Spline(k, 3), DVec3::new(200.0, 220.0, 0.0));
    let doc = ed.doc.as_ref().unwrap();
    let new: Vec<&MapSpline> = doc.tiles.values().flat_map(|t| &t.tile.splines).filter(|s| s.id != 2 && s.id != 3).collect();
    assert!(!new.is_empty() && new.iter().all(|s| s.radius.abs() <= 40.0 + 1e-6), "{:?}", new.iter().map(|s| s.radius).collect::<Vec<_>>());
    assert!(new.iter().any(|s| s.radius.abs() > 39.0));
    assert!(spline_of(&ed, 2).next_id != 0 && spline_of(&ed, 3).prev_id != 0);
}

#[test]
fn an_end_is_put_to_an_object() {
    let (mut ed, mut a, _) = classic(Tab::Splines);
    let k = (0, 0);
    ed.select(Some(Sel::Spline(k, 2)));
    ed.classic_arm(Pick::AlignTo(true));
    click(&mut ed, &mut a, Sel::Object(k, 1), DVec3::new(50.0, 50.0, 0.0));
    // (an object with no points for roads: its middle, the spline's way kept)
    assert!((end_at(&ed, 2, true).truncate() - DVec2::new(50.0, 50.0)).length() < 1e-6);
    assert!(spline_of(&ed, 2).heading.abs() < 1e-6);
}

#[test]
fn an_object_is_hung_on_another() {
    let (mut ed, mut a, _) = classic(Tab::Objects);
    let k = (0, 0);
    add_object(ed.doc.as_mut().unwrap(), k, 5, 60.0, 50.0);
    ed.select(Some(Sel::Object(k, 5)));
    ed.classic_arm(Pick::AttachTo);
    click(&mut ed, &mut a, Sel::Object(k, 1), DVec3::new(50.0, 50.0, 0.0));
    let t = &ed.doc.as_ref().unwrap().tiles[&k].tile;
    assert_eq!((t.objects.len(), t.attach_objects.len()), (1, 1));
    assert_eq!(t.attach_objects[0].parent_id, Some(1));
    assert_eq!(ed.selected, Some(Sel::Object(k, 5)));
    ed.undo();
    assert_eq!(objects(&ed), 2);
}

#[test]
fn the_prior_tab_only_sets_where_it_is_asked_to() {
    let (mut ed, mut a, _) = classic(Tab::Priority);
    let k = (0, 0);
    add_object(ed.doc.as_mut().unwrap(), k, 5, 55.0, 50.0);
    add_object(ed.doc.as_mut().unwrap(), k, 6, 200.0, 50.0);
    ed.hover = Some(Sel::Object(k, 1));
    ed.cursor = Some(DVec3::new(50.0, 50.0, 0.0));
    assert!(!ed.classic_press(&mut a), "it selects at first");
    ed.classic.priority_by = Priority::Circle;
    ed.classic.priority = 2;
    assert!(ed.classic_press(&mut a));
    let p = |ed: &Editor, id| crate::detail::of(ed.doc.as_ref().unwrap(), id);
    assert_eq!([p(&ed, 1), p(&ed, 5), p(&ed, 6)], [2, 2, 0]);
    ed.undo();
    assert_eq!([p(&ed, 1), p(&ed, 5)], [0, 0]);
}

#[test]
fn splines_are_listed_for_export_by_clicks() {
    let (mut ed, mut a, _) = classic(Tab::SplineExport);
    let (s, at) = (Sel::Spline((0, 0), 2), DVec3::new(100.0, 110.0, 0.0));
    click(&mut ed, &mut a, s, at);
    assert!(ed.classic_export_text().unwrap().contains("[spline"));
    click(&mut ed, &mut a, s, at);
    assert!(ed.classic_export_text().is_none());
}

#[test]
fn a_click_makes_and_removes_no_tile() {
    let (mut ed, mut a, lib) = classic(Tab::Tile);
    let n = ed.doc.as_ref().unwrap().tiles.len();
    ed.cursor = Some(DVec3::new(-20.0, 50.0, 0.0));
    ed.left_press(&mut a, &lib, false);
    ed.classic_right_click();
    assert_eq!(ed.doc.as_ref().unwrap().tiles.len(), n);
}

#[test]
fn a_tool_chosen_elsewhere_brings_its_tab_up() {
    let (mut ed, mut assets, lib) = classic(Tab::Objects);
    for tab in Tab::ALL {
        ed.classic_open(tab);
        ed.classic_tick(&mut assets, &lib);
        ed.classic_tick(&mut assets, &lib);
        assert_eq!(ed.classic.tab, tab);
    }
    ed.set_tool(Tool::Terrain);
    ed.classic_tick(&mut assets, &lib);
    assert_eq!(ed.classic.tab, Tab::Terrain);
    ed.set_tool(Tool::Select);
    ed.classic_tick(&mut assets, &lib);
    assert_eq!(ed.classic.tab, Tab::Objects);
}
