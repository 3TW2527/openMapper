//! A track that several trips drive: before the way of one of them is changed, it is asked
//! whether the track changes for all of them or the trip gets a copy under a new name. The
//! edit is held back until then.

use super::*;

/// What was to be changed.
enum Held {
    /// The timetable with the edit made, its way not found yet.
    Edited(Box<Timetable>),
    /// The trip's paths picked by hand.
    Way(Vec<usize>),
}

/// The question, and the edit that waits for it.
pub(super) struct Ask {
    trip: String,
    held: Held,
    /// The timetable's count of changes when it was asked: changed since, the edit is dropped.
    edit: u64,
    /// What the trips drove on before the edit.
    ways: HashMap<String, Ways>,
    /// The new track's name, once a copy is chosen.
    name: Option<String>,
    /// That name can't be used.
    bad: bool,
}

impl TimetableUi {
    /// The way of `trip` may not be changed yet: others drive its track, and it was not said
    /// that they are to follow.
    pub(super) fn must_ask(&self, tt: &Timetable, trip: &str) -> bool {
        self.for_all.as_deref() != Some(&lower(trip)) && !tt.sharers(trip).is_empty()
    }

    /// The paths picked for `trip` wait for an answer (false: nobody else drives its track).
    pub(super) fn hold_way(&mut self, tt: &Timetable, trip: &str, lanes: &[usize]) -> bool {
        if !self.must_ask(tt, trip) {
            return false;
        }
        self.ask = Some(Ask { trip: trip.to_string(), held: Held::Way(lanes.to_vec()), edit: tt.edit, ways: self.ways.clone(), name: None, bad: false });
        true
    }

    /// The edits of this frame, taken back until it is answered where they change the way of a
    /// trip that shares its track (`before`, `ways`: as it was before them).
    pub(super) fn hold_edits(&mut self, doc: &mut Document, before: &Timetable, ways: HashMap<String, Ways>) {
        if self.ask.is_some() {
            return;
        }
        let Some(trip) = self.trip.clone().filter(|t| doc.timetable.reroute.contains(&lower(t)) && before.trip(t).is_some()) else { return };
        // (after a copy was made it drives a track of its own)
        if self.must_ask(&doc.timetable, &trip) {
            let held = std::mem::replace(&mut doc.timetable, before.clone());
            self.ask = Some(Ask { trip, held: Held::Edited(Box::new(held)), edit: before.edit, ways, name: None, bad: false });
            self.shown = None;
        }
    }

    /// The question, and what its answer does.
    pub(super) fn ask_shared(&mut self, ctx: &egui::Context, doc: &mut Document) {
        let Some(mut ask) = self.ask.take() else { return };
        let others = doc.timetable.sharers(&ask.trip);
        if doc.timetable.edit != ask.edit || others.is_empty() {
            self.ways = ask.ways;
            return;
        }
        let track = doc.timetable.track_of(&ask.trip).to_string();
        let (mut all, mut copy, mut cancel) = (false, false, false);
        let modal = egui::Modal::new(egui::Id::new("tt shared track")).show(ctx, |ui| {
            ui.set_width(430.0);
            ui.label(RichText::new(tr("Other trips drive this track too", "По этому пути ездят и другие рейсы")).strong().color(pal().text_strong));
            ui.add_space(4.0);
            ui.label(format!("{} {track}", tr("Track:", "Путь:")));
            egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                ui.label(format!("{} {}", tr("Trips:", "Рейсы:"), std::iter::once(&ask.trip).chain(&others).cloned().collect::<Vec<_>>().join(", ")));
            });
            ui.add_space(6.0);
            match &mut ask.name {
                None => {
                    ui.label(tr("Change it for all of them, or make a copy for this trip only?", "Изменить его для всех или сделать копию только для этого рейса?"));
                    ui.separator();
                    crate::ui::button_row(ui, |ui| {
                        cancel = ui.button(tr("Cancel", "Отмена")).clicked();
                        if ui.button(icons::labelled(Icon::Copy, tr("Make a copy…", "Сделать копию…"))).clicked() {
                            ask.name = Some(doc.timetable.free_track_name(&ask.trip));
                        }
                        all = ui.button(icons::labelled(Icon::Route, tr("Edit for all", "Изменить для всех"))).clicked();
                    });
                }
                Some(name) => {
                    ui.horizontal(|ui| {
                        ui.label(tr("Name of the new track", "Имя нового пути"));
                        let r = ui.add(egui::TextEdit::singleline(name).desired_width(220.0));
                        if r.changed() {
                            ask.bad = false;
                        }
                        copy = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if !r.has_focus() && !copy && ui.memory(|m| m.focused().is_none()) {
                            r.request_focus();
                        }
                    });
                    if ask.bad {
                        ui.label(RichText::new(tr("That name is taken or can't be a file name", "Это имя занято или не годится для файла")).color(pal().error));
                    }
                    ui.separator();
                    crate::ui::button_row(ui, |ui| {
                        cancel = ui.button(tr("Cancel", "Отмена")).clicked();
                        copy |= ui.button(icons::labelled(Icon::Copy, tr("Make the copy", "Сделать копию"))).clicked();
                    });
                }
            }
        });
        if cancel || (modal.should_close() && !all && !copy) {
            self.ways = ask.ways;
            self.shown = None;
            return;
        }
        if all {
            self.answer(doc, ask, None);
        } else if copy {
            let name = ask.name.clone().unwrap_or_default();
            self.answer(doc, ask, Some(&name));
        } else {
            self.ask = Some(ask);
        }
    }

    /// The edit made that waited: on a copy of the track under the name `copy`, or for all.
    fn answer(&mut self, doc: &mut Document, mut ask: Ask, copy: Option<&str>) {
        if let Some(name) = copy {
            // (the copy made where the edit is; the track the others drive stays picked by hand
            // or not, as it was)
            let hand = doc.timetable.by_hand(&ask.trip);
            let track = doc.timetable.track_of(&ask.trip).to_string();
            let tt = match &mut ask.held {
                Held::Edited(tt) => &mut **tt,
                Held::Way(_) => &mut doc.timetable,
            };
            if tt.copy_track(&ask.trip, name).is_none() {
                ask.bad = true;
                self.ask = Some(ask);
                return;
            }
            tt.set_track_by_hand(&track, hand);
        } else {
            self.for_all = Some(lower(&ask.trip));
        }
        match ask.held {
            Held::Edited(tt) => {
                doc.timetable = *tt;
                doc.timetable.touch_trip(&ask.trip);
            }
            Held::Way(lanes) => self.set_way(doc, &ask.trip, &lanes),
        }
        self.shown = None;
    }

    /// The other trips of `trip`'s track follow its change (`was`: the track before).
    pub(super) fn others_follow(&mut self, doc: &mut Document, trip: &str, was: Option<Vec<omsi_timetable::TrackEntry>>) {
        let (Some(net), Some(was)) = (&self.net, was) else { return };
        let others = doc.timetable.sharers(trip);
        if others.is_empty() {
            return;
        }
        let stands: HashMap<i64, DVec3> = self.stops.iter().map(|s| (s.id, s.pos)).collect();
        let (order, left_hand) = (doc.order.clone(), doc.global.left_hand_traffic);
        let left = doc.timetable.follow(net, &order, trip, &was, left_hand, |id| stands.get(&id).copied());
        for t in &others {
            self.routed.remove(&lower(t));
            self.problems.remove(&lower(t));
        }
        if !left.is_empty() {
            let text = format!("{} {}", tr("The changed track no longer passes every stop of these trips; they keep it as it was, as a track of their own:", "Изменённый путь проходит не все остановки этих рейсов; у них остаётся прежний, как собственный:"), left.join(", "));
            log::info!("timetable: {text}");
            self.notes.push(text);
        }
    }

    /// The question on the line's first trip that shares its track, for checks without a person
    /// at the screen.
    pub(super) fn ask_at_once(&mut self, doc: &Document) {
        let Some(l) = self.line.as_ref().and_then(|l| doc.timetable.lines.iter().find(|x| &x.name == l)) else { return };
        if let Some(t) = line_trips(&doc.timetable, l).into_iter().find(|t| !doc.timetable.sharers(t).is_empty()) {
            self.select_trip(Some(t.clone()));
            self.hold_way(&doc.timetable, &t, &[]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map whose trips A and B drive track A.
    fn shared(name: &str) -> (TimetableUi, Editor, String) {
        use crate::timetable::tests::{authored, road_net, stand};
        let mut doc = crate::doc::tests::sample_map(&crate::doc::tests::scratch(name));
        let (dir, tt) = authored(name);
        let _ = std::fs::remove_dir_all(dir);
        doc.timetable = tt;
        let mut ui = TimetableUi::new();
        for id in 1..=3 {
            let p = stand(id).unwrap();
            doc.tiles.get_mut(&(0, 0)).unwrap().tile.objects.push(omsi_map::MapObject { file: "Sceneryobjects\\Generic\\bus_stop.sco".into(), id, pos: [p.x, p.y, 0.0], flag: 7, ..Default::default() });
            ui.stops.push(MapStop { tile: (0, 0), id, pos: p, name: id.to_string(), kind: Default::default(), people: crate::stops::StopSettings::new("", Default::default()), heading: 0.0, spot: id });
        }
        ui.net = Some(std::sync::Arc::new(road_net()));
        ui.select_trip(Some("B".into()));
        let mut ed = Editor::default();
        ed.doc = Some(doc);
        (ui, ed, "A".into())
    }

    /// The middle stop of trip B taken out, as the window does it.
    fn edit(ui: &mut TimetableUi, doc: &mut Document) {
        let before = doc.timetable.clone();
        doc.timetable.trip_mut("B").unwrap().stations.remove(1);
        doc.timetable.touch_route("B");
        ui.hold_edits(doc, &before, ui.ways.clone());
    }

    #[test]
    fn an_edit_of_a_shared_track_waits_for_the_answer() {
        let _map = crate::doc::one_map();
        let (mut ui, mut ed, a) = shared("tt-share-wait");
        let doc = ed.doc.as_mut().unwrap();
        edit(&mut ui, doc);
        assert_eq!(doc.timetable.trip("B").unwrap().stations.len(), 3, "not made yet");
        // a name that is taken is asked for again, the edit still waiting
        let ask = ui.ask.take().unwrap();
        ui.answer(doc, ask, Some(&a));
        let ask = ui.ask.take().unwrap();
        assert!(ask.bad);
        let before = doc.timetable.clone();
        ui.answer(doc, ask, Some("B short"));
        assert_eq!((doc.timetable.trip("B").unwrap().stations.len(), doc.timetable.track_of("B")), (2, "B short"));
        ui.hold_edits(doc, &before, HashMap::new());
        assert!(ui.ask.is_none(), "asked once");
        ui.reroute(doc);
        assert!(doc.timetable.sharers(&a).is_empty());
        edit_again(&mut ui, doc);
    }

    /// (on a track of its own nothing is asked)
    fn edit_again(ui: &mut TimetableUi, doc: &mut Document) {
        let before = doc.timetable.clone();
        doc.timetable.touch_route("B");
        ui.hold_edits(doc, &before, HashMap::new());
        assert!(ui.ask.is_none());
    }

    #[test]
    fn an_edit_for_all_is_asked_once_for_the_trip_shown() {
        let _map = crate::doc::one_map();
        let (mut ui, mut ed, a) = shared("tt-share-all");
        let doc = ed.doc.as_mut().unwrap();
        edit(&mut ui, doc);
        let ask = ui.ask.take().unwrap();
        ui.answer(doc, ask, None);
        ui.reroute(doc);
        assert_eq!((doc.timetable.trip("B").unwrap().stations.len(), doc.timetable.trip(&a).unwrap().stations.len()), (2, 3));
        assert_eq!(doc.timetable.track_of("B"), a);
        edit_again(&mut ui, doc);
        // shown anew it is asked again, and paths picked by hand wait as well
        ui.select_trip(Some("B".into()));
        assert!(ui.hold_way(&doc.timetable, "B", &[]));
    }

    #[test]
    fn a_click_chooses_a_path_and_the_next_edits_after_it() {
        use super::super::way::After;
        let _map = crate::doc::one_map();
        let (mut ui, mut ed, _) = shared("tt-edit-after");
        let doc = ed.doc.as_mut().unwrap();
        edit(&mut ui, doc);
        let ask = ui.ask.take().unwrap();
        ui.answer(doc, ask, Some("B own"));
        ui.ask = None;
        ui.reroute(doc);
        let lane = |ui: &TimetableUi, id: i64| ui.net.as_ref().unwrap().lanes.iter().position(|l| l.key.id == id).unwrap();
        let ids = |ui: &TimetableUi, ed: &Editor| -> Vec<i64> { super::super::way::saved_lanes(ui.net.as_ref().unwrap(), ed.doc.as_ref().unwrap(), "B").unwrap().iter().map(|&l| ui.net.as_ref().unwrap().lanes[l].key.id).collect() };
        let six: Vec<usize> = (1..=6).map(|i| lane(&ui, i)).collect();
        ui.set_way(ed.doc.as_mut().unwrap(), "B", &six);
        assert!(ui.ask.is_none());
        ui.edit_paths(true);
        ui.way_keep = true;
        let mut click = |ui: &mut TimetableUi, ed: &mut Editor, x: f64, y: f64| {
            ui.update_shown(ed);
            let p = DVec3::new(x, y, 0.0);
            (ed.picked, ed.aim) = (Some((None, Some(p))), Some((p + DVec3::Z * 50.0, -DVec3::Z)));
            ui.click_path(ed);
            ui.reroute(ed.doc.as_mut().unwrap());
        };
        // off the way with none of its paths chosen: nothing changes
        click(&mut ui, &mut ed, 300.0, 40.0);
        assert_eq!((ids(&ui, &ed), ui.way_at), (vec![1, 2, 3, 4, 5, 6], None));
        click(&mut ui, &mut ed, 150.0, 1.0);
        assert_eq!((ids(&ui, &ed), ui.way_at), (vec![1, 2, 3, 4, 5, 6], Some(After::Path(1))));
        click(&mut ui, &mut ed, 300.0, 40.0);
        assert_eq!(ids(&ui, &ed), [1, 2, 11, 12, 13, 5, 6]);
        assert_eq!(ui.way_at, Some(After::Path(3)), "goes on after the path clicked");
        // nothing there
        click(&mut ui, &mut ed, 300.0, 90.0);
        assert_eq!(ids(&ui, &ed), [1, 2, 11, 12, 13, 5, 6]);
        // a waypoint: one click, no path chosen first
        use super::super::way::Mode;
        ui.set_way(ed.doc.as_mut().unwrap(), "B", &six);
        ui.edit_paths_by(Mode::Via);
        click(&mut ui, &mut ed, 300.0, 40.0);
        assert!(ids(&ui, &ed).contains(&12), "{:?}", ids(&ui, &ed));
        assert_eq!((ids(&ui, &ed)[..2].to_vec(), ids(&ui, &ed).last().copied()), (vec![1, 2], Some(6)));
        // one on the way already changes nothing, nor one with no path there
        let was = ids(&ui, &ed);
        click(&mut ui, &mut ed, 150.0, 1.0);
        click(&mut ui, &mut ed, 300.0, 90.0);
        assert_eq!(ids(&ui, &ed), was);
        // taken out: one path, then with Shift all up to another; one off the way changes nothing
        ui.set_way(ed.doc.as_mut().unwrap(), "B", &six);
        ui.edit_paths_by(Mode::Remove);
        click(&mut ui, &mut ed, 300.0, 40.0);
        assert_eq!(ids(&ui, &ed), [1, 2, 3, 4, 5, 6]);
        click(&mut ui, &mut ed, 150.0, 1.0);
        assert_eq!(ids(&ui, &ed), [1, 3, 4, 5, 6]);
        ed.shift_held = true;
        click(&mut ui, &mut ed, 350.0, 1.0);
        assert_eq!(ids(&ui, &ed), [1, 5, 6]);
        ed.shift_held = false;
        click(&mut ui, &mut ed, 550.0, 1.0);
        assert_eq!(ids(&ui, &ed), [1, 5]);
        ed.shift_held = true;
        click(&mut ui, &mut ed, 50.0, 1.0);
        assert!(ids(&ui, &ed).is_empty());
    }

    #[test]
    fn a_waypoint_is_shown_first_and_gives_the_way_back() {
        let _map = crate::doc::one_map();
        let (mut ui, mut ed, _) = shared("tt-via-preview");
        let doc = ed.doc.as_mut().unwrap();
        edit(&mut ui, doc);
        let ask = ui.ask.take().unwrap();
        ui.answer(doc, ask, Some("B own"));
        ui.reroute(doc);
        let lane = |ui: &TimetableUi, id: i64| ui.net.as_ref().unwrap().lanes.iter().position(|l| l.key.id == id).unwrap();
        let ids = |ui: &TimetableUi, ed: &Editor| -> Vec<i64> { super::super::way::saved_lanes(ui.net.as_ref().unwrap(), ed.doc.as_ref().unwrap(), "B").unwrap().iter().map(|&l| ui.net.as_ref().unwrap().lanes[l].key.id).collect() };
        let track = |ed: &Editor| ed.doc.as_ref().unwrap().timetable.track("B").unwrap().entries.clone();
        let (was, entries) = (ids(&ui, &ed), track(&ed));
        ui.update_shown(&ed);
        assert!(ui.steered("B"));
        assert!(was.contains(&12) && !was.contains(&3), "it goes round: {was:?}");
        // the piece straightened is shown, and waits
        let leg = 0;
        ui.ask_straight(ed.doc.as_ref().unwrap(), "B", leg);
        let s = ui.straight.as_ref().unwrap().plan.as_ref().ok().unwrap();
        assert!(s.now < s.was && s.route.lanes.contains(&lane(&ui, 3)));
        // a click on any path between two stops means that piece
        ui.edit_paths_by(super::super::way::Mode::Straight);
        assert!(ui.page == Page::Track && ui.straight.is_none());
        let stops: Vec<usize> = ui.shown.as_ref().unwrap().3.stops.iter().map(|s| s.0).collect();
        for (leg, w) in stops.windows(2).enumerate() {
            assert!((w[0]..w[1]).all(|k| ui.leg_of("B", k) == Some(leg)) && ui.paths_of_leg(leg).len() == w[1] - w[0] + 1);
        }
        assert_eq!(ui.leg_of("B", usize::MAX), Some(stops.len() - 2), "past the last stop: the last piece");
        // the other page ends what clicks on the map did
        ui.ask_straight(ed.doc.as_ref().unwrap(), "B", leg);
        ui.open_page(Page::Stops);
        assert!(!ui.way_edit && !ui.picking && ui.straight.is_none() && ui.page == Page::Stops);
        assert!(!ui.show_people && !ui.show_lines, "only when asked for");
        // so is a waypoint
        let three = lane(&ui, 3);
        let doc = ed.doc.as_mut().unwrap();
        let p = ui.plan_via(doc, "B", three, &[]).ok().unwrap();
        assert!(p.route.lanes.contains(&three) && p.now < p.was && !p.out);
        assert!(doc.timetable.vias("B").is_empty() && matches!(ui.plan_via(doc, "B", lane(&ui, 12), &[]), Err(crate::timetable::steer::Why::Already)));
        assert_eq!((ids(&ui, &ed), track(&ed)), (was.clone(), entries.clone()));
        // made
        let doc = ed.doc.as_mut().unwrap();
        assert_eq!(ui.click_via(doc, "B", three, vec![three]), None);
        ui.reroute(doc);
        assert_eq!(doc.timetable.vias("B").iter().map(|v| (v.after, v.path.id)).collect::<Vec<_>>(), [(leg, 3)]);
        ui.update_shown(&ed);
        assert!(ids(&ui, &ed).contains(&3) && !ids(&ui, &ed).contains(&12), "{:?}", ids(&ui, &ed));
        // clicked again it is taken out: the track is as it was read
        let doc = ed.doc.as_mut().unwrap();
        ui.click_via(doc, "B", three, vec![three]);
        ui.reroute(doc);
        assert!(doc.timetable.vias("B").is_empty());
        assert_eq!((ids(&ui, &ed), track(&ed)), (was, entries));
        // keeping detours is asked for anew with each trip
        ui.way_keep = true;
        ui.select_trip(Some("B".into()));
        assert!(!ui.way_keep && ui.straight.is_none());
    }
}
