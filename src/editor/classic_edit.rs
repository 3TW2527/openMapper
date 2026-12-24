//! OMSI classic: what the fields and buttons of its tabs do to the selection (the panel
//! itself is `ui/classic_panel.rs`), and the clicks they wait for.

use super::*;
use crate::classic::{Pick, Priority, Tab};
use crate::complete;

/// A number of an object in the Objects tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectField {
    X,
    Y,
    Z,
    Rot,
    Pitch,
    Bank,
}

/// A number of a spline in the Splines tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplineField {
    Z,
    Rot,
    Length,
    /// The bend over the whole piece (degrees, to the right).
    Angle,
    Radius,
    DeltaH,
}

/// How near the click an object must be to be given its priority (m), where none was hit.
const DISC: f64 = 0.4;

/// The bend of a spline over its whole length, degrees (to the right above 0).
pub fn bend_angle(s: &MapSpline) -> f64 {
    if s.radius == 0.0 { 0.0 } else { (s.length / s.radius).to_degrees() }
}

impl Editor {
    /// A number typed for an object: x and y in its tile, z over the ground (over the sea for
    /// one at an absolute height), as the map file has them.
    pub fn classic_set_object(&mut self, k: TileKey, id: i64, f: ObjectField, v: f64) {
        let Some(o) = self.doc.as_ref().and_then(|d| selection::any_object(d, k, id)).cloned() else { return };
        let free = o.parent_id.is_none();
        if free && matches!(f, ObjectField::X | ObjectField::Y) {
            let org = tile_origin(k);
            let (x, y) = if f == ObjectField::X { (v, o.pos[1]) } else { (o.pos[0], v) };
            self.put_object(k, id, org + DVec2::new(x, y));
            return;
        }
        self.begin_panel_step(tr("Edit object", "Изменение объекта"));
        let Some(doc) = self.doc.as_mut() else { return };
        self.history.touch_tile(doc, k);
        self.history.touch_global(doc);
        if let Some(o) = selection::any_object_mut(doc, k, id) {
            match f {
                ObjectField::X => o.pos[0] = v,
                ObjectField::Y => o.pos[1] = v,
                ObjectField::Z => o.pos[2] = v,
                ObjectField::Rot => o.rot[0] = v,
                ObjectField::Pitch => o.rot[1] = v,
                ObjectField::Bank => o.rot[2] = v,
            }
        }
        if let Some(t) = doc.tiles.get_mut(&k) {
            t.touch_content();
        }
        sync_entry_points(doc);
    }

    /// A number typed for a spline. What is linked on after it goes with its end.
    pub fn classic_set_spline(&mut self, k: TileKey, id: i64, f: SplineField, v: f64) {
        let Some(s) = self.doc.as_ref().and_then(|d| d.spline(k, id)).cloned() else { return };
        match f {
            SplineField::Length if v > 0.01 => self.shape_request = Some((k, id, v, s.radius)),
            SplineField::Radius => self.shape_request = Some((k, id, s.length, v)),
            SplineField::Angle => {
                // (a bend gets longer or shorter at its own radius, a straight is bent as long
                // as it is)
                let a = v.to_radians();
                let (length, radius) = if a.abs() < 1e-9 {
                    (s.length, 0.0)
                } else if s.radius == 0.0 {
                    (s.length, s.length / a)
                } else {
                    (a.abs() * s.radius.abs(), s.radius.abs() * a.signum())
                };
                self.shape_request = Some((k, id, length, radius));
            }
            SplineField::DeltaH => {
                let Some((start, _)) = self.end_pose(k, id, false) else { return };
                self.set_spline_end(k, id, true, Some(start.z + v), None);
            }
            SplineField::Z => {
                let Some((start, _)) = self.end_pose(k, id, false) else { return };
                let Some((end, _)) = self.end_pose(k, id, true) else { return };
                self.set_spline_end(k, id, false, Some(v), None);
                self.set_spline_end(k, id, true, Some(end.z + v - start.z), None);
            }
            SplineField::Rot => {
                let Some((start, _)) = self.end_pose(k, id, false) else { return };
                self.begin_panel_step(tr("Edit road", "Изменение дороги"));
                self.classic_stand_spline(k, id, start, v);
            }
            _ => {}
        }
    }

    pub fn classic_set_mirror(&mut self, k: TileKey, id: i64, on: bool) {
        let Some(doc) = self.doc.as_mut() else { return };
        self.history.begin(tr("Edit road", "Изменение дороги"));
        self.history.touch_tile(doc, k);
        if let Some(t) = doc.tiles.get_mut(&k) {
            if let Some(s) = t.tile.splines.iter_mut().find(|s| s.id == id && !s.deleted) {
                s.mirror = on;
            }
            t.touch_content();
        }
        self.history.commit();
        self.classic.shape.mirror = on;
    }

    /// The spline taken so that it starts at `start` pointing `heading`, the ones linked on
    /// after it with it (within the open step).
    fn classic_stand_spline(&mut self, k: TileKey, id: i64, start: DVec3, heading: f64) {
        let Some((end, end_h)) = self.end_pose(k, id, true) else { return };
        let Some(doc) = self.doc.as_mut() else { return };
        let Some(from) = selection::origin_of(doc, Sel::Spline(k, id)) else { return };
        let turn = heading - from.heading;
        selection::transform(doc, &mut self.history, &[from], from.pos, turn, start.truncate() - from.pos);
        if let Some(t) = doc.tiles.get_mut(&k) {
            if let Some(s) = t.tile.splines.iter_mut().find(|s| s.id == id && !s.deleted) {
                s.pos[2] = start.z;
            }
            t.touch_content();
        }
        if let Some((to, to_h)) = self.end_pose(k, id, true) {
            self.relay(id, end, end_h, to, to_h);
        }
    }

    /// Split!: the selected spline cut in the middle.
    pub fn classic_split(&mut self) {
        if let Some(Sel::Spline(k, id)) = self.selected {
            if let Some(len) = self.doc.as_ref().and_then(|d| d.spline(k, id)).map(|s| s.length) {
                self.cut_spline(k, id, len / 2.0);
            }
        }
    }

    /// A button of the tab waits for a click in the view (again: it no longer does).
    pub fn classic_arm(&mut self, p: Pick) {
        self.classic.pick = if self.classic.pick == Some(p) { None } else { Some(p) };
        if self.classic.pick.is_some() {
            self.set_tool(Tool::Select);
            self.toast(p.hint());
        }
    }

    /// A left click the mode takes for itself: a button waited for it, or the open tab does
    /// something else with clicks than select.
    pub fn classic_press(&mut self, assets: &mut Assets) -> bool {
        if !self.classic.on || self.doc.is_none() {
            return false;
        }
        if let Some(p) = self.classic.pick.take() {
            self.classic_picked(assets, p);
            return true;
        }
        match self.classic.tab {
            // (a tile is made and taken away by the tab's buttons, never by a stray click)
            Tab::Tile => {
                self.look_request = self.cursor.map(|c| c.truncate()).filter(|p| self.doc.as_ref().is_some_and(|d| d.tiles.contains_key(&tile_of(*p))));
                true
            }
            Tab::StationLinks if self.classic.wants_click && self.tool == Tool::Select => {
                self.classic.clicked = Some((self.hover, self.cursor));
                true
            }
            Tab::SplineExport if self.tool == Tool::Select => {
                if let Some(Sel::Spline(k, id)) = self.hover {
                    match self.classic.export.iter().position(|e| *e == (k, id)) {
                        Some(i) => {
                            self.classic.export.remove(i);
                        }
                        None => self.classic.export.push((k, id)),
                    }
                    self.classic_show_export();
                }
                true
            }
            Tab::Priority if self.tool == Tool::Select && self.classic.priority_by != Priority::Select => {
                self.classic_priority_click();
                true
            }
            _ => false,
        }
    }

    /// The list of the Spline-Exp. tab is what is selected in the view.
    pub fn classic_show_export(&mut self) {
        let sels: Vec<Sel> = self.classic.export.iter().map(|(k, id)| Sel::Spline(*k, *id)).collect();
        self.set_selection(sels);
        self.classic.last = self.selected;
    }

    /// The splines of that list as text, each as a tile file has it, tile by tile.
    pub fn classic_export_text(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        let mut out = String::new();
        let mut keys: Vec<TileKey> = self.classic.export.iter().map(|e| e.0).collect();
        keys.sort();
        keys.dedup();
        for k in keys {
            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("Tile {} {}\n\n", k.0, k.1));
            for s in self.classic.export.iter().filter(|e| e.0 == k).filter_map(|e| doc.spline(k, e.1)) {
                crate::doc::save::spline(&mut out, s);
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// Labels...: one of the texts an object shows.
    pub fn classic_set_label(&mut self, k: TileKey, id: i64, i: usize, text: String) {
        self.begin_panel_step(tr("Edit object", "Изменение объекта"));
        let Some(doc) = self.doc.as_mut() else { return };
        self.history.touch_tile(doc, k);
        if let Some(o) = selection::any_object_mut(doc, k, id) {
            while o.extra.len() <= i {
                o.extra.push(String::new());
            }
            o.extra[i] = text;
            o.flag = o.flag.max(o.extra.len() as i32);
        }
        if let Some(t) = doc.tiles.get_mut(&k) {
            t.touch_content();
        }
    }

    fn classic_picked(&mut self, assets: &mut Assets, p: Pick) {
        let click = self.cursor.map(|c| c.truncate());
        match (p, self.selected, self.hover) {
            (Pick::NewParent, Some(Sel::Spline(k, id)), Some(Sel::Spline(pk, pid))) if pid != id => self.classic_new_parent(k, id, pk, pid, click),
            (Pick::CompleteTo, Some(Sel::Spline(k, id)), Some(Sel::Spline(bk, bid))) if bid != id => self.classic_complete(k, id, bk, bid, click),
            (Pick::AlignTo(end), Some(Sel::Spline(k, id)), Some(Sel::Object(ok, oid))) => self.classic_align(assets, k, id, ok, oid, end, click),
            (Pick::AttachTo, Some(Sel::Object(k, id)), Some(Sel::Object(pk, pid))) if pid != id => self.classic_attach(k, id, pk, pid),
            _ => self.toast(tr("Nothing of the kind there: nothing changed", "Там нет ничего подходящего: ничего не изменено")),
        }
    }

    /// The free ends of a spline, the one nearest `click` first.
    fn classic_free_end(&self, k: TileKey, id: i64, click: Option<DVec2>) -> Option<complete::End> {
        let ends = complete::free_ends(self.doc.as_ref()?, &[(k, id)]);
        let far = |e: &complete::End| click.map(|c| (e.pos.truncate() - c).length()).unwrap_or(0.0);
        ends.into_iter().min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Set New Parent: the spline goes on from the free end of another, linked to it.
    fn classic_new_parent(&mut self, k: TileKey, id: i64, pk: TileKey, pid: i64, click: Option<DVec2>) {
        let Some(doc) = self.doc.as_ref() else { return };
        if crate::reshape::chain_after(doc, id).iter().any(|c| c.1 == pid) {
            self.error(tr("That spline goes on from this one: it cannot be its parent as well", "Тот сплайн сам продолжает этот: он не может быть и его началом"));
            return;
        }
        let Some(e) = self.classic_free_end(pk, pid, click) else {
            self.error(tr("Both ends of that spline are taken", "Оба конца того сплайна заняты"));
            return;
        };
        self.history.begin(tr("Set New Parent", "Новый предшественник"));
        let old = doc.spline(k, id).map(|s| s.prev_id).unwrap_or(0);
        if let Some((ok, _)) = doc.find_spline(old) {
            let doc = self.doc.as_mut().unwrap();
            self.history.touch_tile(doc, ok);
            if let Some(t) = doc.tiles.get_mut(&ok) {
                for o in t.tile.splines.iter_mut().filter(|o| o.id == old) {
                    for l in [&mut o.prev_id, &mut o.next_id] {
                        if *l == id {
                            *l = 0;
                        }
                    }
                }
                t.touch_content();
            }
        }
        self.classic_stand_spline(k, id, e.pos, e.heading);
        let doc = self.doc.as_mut().unwrap();
        self.history.touch_tile(doc, pk);
        self.history.touch_tile(doc, k);
        for (tile, spline, end, to) in [(pk, pid, e.at_end, id), (k, id, false, pid)] {
            if let Some(t) = doc.tiles.get_mut(&tile) {
                if let Some(s) = t.tile.splines.iter_mut().find(|s| s.id == spline && !s.deleted) {
                    if end { s.next_id = to } else { s.prev_id = to }
                }
                t.touch_content();
            }
        }
        self.history.commit();
    }

    /// Complete to… with max. Radius: new pieces from the free end of the selected spline to
    /// that of another, no curve of them wider than the radius chosen.
    fn classic_complete(&mut self, k: TileKey, id: i64, bk: TileKey, bid: i64, click: Option<DVec2>) {
        let Some(b) = self.classic_free_end(bk, bid, click) else {
            self.error(tr("Both ends of that spline are taken", "Оба конца того сплайна заняты"));
            return;
        };
        let Some(a) = self.classic_free_end(k, id, Some(b.pos.truncate())) else {
            self.error(tr("Both ends of the selected spline are taken", "Оба конца выбранного сплайна заняты"));
            return;
        };
        let max = self.classic.options.max_radius;
        self.complete_between(a, b, Some(max));
    }

    /// Align Start (End) to Obj.: that end goes to the nearest point the object has for roads
    /// (a crossing's arm), pointing out of it, or to its middle if it has none.
    #[allow(clippy::too_many_arguments)]
    fn classic_align(&mut self, assets: &mut Assets, k: TileKey, id: i64, ok: TileKey, oid: i64, at_end: bool, click: Option<DVec2>) {
        let Some(doc) = self.doc.as_ref() else { return };
        let (Some(o), Some(s)) = (doc.object(ok, oid), doc.spline(k, id).cloned()) else { return };
        let m = assets.object(&o.file);
        let abs = m.as_ref().is_some_and(|m| m.abs_height);
        let helpers: Vec<[f32; 4]> = m.map(|m| m.helpers.iter().map(|h| h.0).collect()).unwrap_or_default();
        let near = click.unwrap_or(tile_origin(ok) + DVec2::new(o.pos[0], o.pos[1]));
        let points = selection::helper_points(doc, ok, oid, abs, &helpers);
        let (to, out) = points.into_iter().min_by(|a, b| (a.0.truncate() - near).length().total_cmp(&(b.0.truncate() - near).length())).unwrap_or_else(|| (doc.object_world(ok, o, abs), if at_end { s.heading + 180.0 } else { s.heading }));
        self.history.begin(tr("Align to object", "Выравнивание по объекту"));
        if at_end {
            let (start, heading) = by_its_end(&s, to, out);
            self.classic_stand_spline(k, id, start, heading);
        } else {
            self.classic_stand_spline(k, id, to, roads::norm_deg(out));
        }
        self.history.commit();
    }

    /// Attach to Object…: the object hangs on another one's point from now on, all else of it
    /// kept.
    fn classic_attach(&mut self, k: TileKey, id: i64, pk: TileKey, pid: i64) {
        let Some(doc) = self.doc.as_mut() else { return };
        if doc.object(k, id).is_none() || doc.object(pk, pid).is_none() {
            return;
        }
        if doc.tiles.values().any(|t| t.tile.attach_objects.iter().any(|a| a.parent_id == Some(id))) {
            self.error(tr("Other objects hang on this one: take them off first", "На этом объекте висят другие: сначала снимите их"));
            return;
        }
        self.history.begin(tr("Attach to object", "Прикрепление к объекту"));
        self.history.touch_tile(doc, k);
        self.history.touch_tile(doc, pk);
        let from = doc.tiles.get_mut(&k).unwrap();
        let i = from.tile.objects.iter().position(|o| o.id == id).unwrap();
        let mut o = from.tile.objects.remove(i);
        from.touch_content();
        o.parent_id = Some(pid);
        o.attach_index = 0;
        o.pos = [0.0; 3];
        o.rot = [0.0; 3];
        let to = doc.tiles.get_mut(&pk).unwrap();
        to.tile.attach_objects.push(o);
        to.touch_content();
        self.history.commit();
        self.select(Some(Sel::Object(pk, id)));
        self.classic.last = self.selected;
    }

    /// AttPntNr.: the point of its parent a hung object is on.
    pub fn classic_attach_point(&mut self, k: TileKey, id: i64, point: usize) {
        self.begin_panel_step(tr("Edit object", "Изменение объекта"));
        let Some(doc) = self.doc.as_mut() else { return };
        self.history.touch_tile(doc, k);
        if let Some(t) = doc.tiles.get_mut(&k) {
            if let Some(o) = t.tile.attach_objects.iter_mut().find(|o| o.id == id) {
                o.attach_index = point;
            }
            t.touch_content();
        }
    }

    // ------------------------------------------------------------------ priorities

    /// Everything with a priority within `r` metres of `p`: (tile, IDCode).
    fn classic_objects_round(&self, p: DVec2, r: f64) -> Vec<(TileKey, i64)> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        let mut out = Vec::new();
        for (k, t) in &doc.tiles {
            let org = tile_origin(*k);
            if !roads::tile_near(org, tile_size(), p, r) {
                continue;
            }
            let near = |o: &MapObject| (org + DVec2::new(o.pos[0], o.pos[1]) - p).length() <= r;
            let here: std::collections::HashSet<i64> = t.tile.objects.iter().filter(|o| near(o)).map(|o| o.id).collect();
            out.extend(here.iter().map(|id| (*k, *id)));
            // (what hangs on one of them goes with it)
            out.extend(t.tile.attach_objects.iter().filter(|o| o.parent_id.is_some_and(|p| here.contains(&p))).map(|o| (*k, o.id)));
            for a in &t.tile.spline_attachments {
                if selection::attachment_view(doc, *k, a.id).is_some_and(|(_, _, o, _)| near(&o)) {
                    out.push((*k, a.id));
                }
            }
        }
        out
    }

    fn classic_priority_click(&mut self) {
        let ids = match (self.classic.priority_by, self.hover, self.cursor) {
            (Priority::Circle, _, Some(c)) => self.classic_objects_round(c.truncate(), self.classic.priority_radius),
            (_, Some(Sel::Object(k, id) | Sel::Attached(k, id)), _) => vec![(k, id)],
            _ => Vec::new(),
        };
        self.classic_set_priority(&ids);
    }

    /// Give these the priority chosen in the tab.
    pub fn classic_set_priority(&mut self, ids: &[(TileKey, i64)]) {
        let p = self.classic.priority;
        let Some(doc) = self.doc.as_mut() else { return };
        let ids: Vec<(TileKey, i64)> = ids.iter().filter(|(_, id)| crate::detail::of(doc, *id) != p).copied().collect();
        if ids.is_empty() {
            return;
        }
        self.history.begin(tr("Set priority", "Приоритет"));
        crate::detail::set(doc, &mut self.history, &ids, p);
        self.history.commit();
        self.toast(format!("{} {p}: {}", tr("Objects now of priority", "Объектов с приоритетом"), ids.len()));
    }

    /// The open tab's marks in the view: the priorities round the middle of it.
    pub(super) fn classic_marks(&self, cam: &crate::camera::Camera, x: &mut FrameExtras) {
        if !self.classic.on || self.classic.tab != Tab::Priority {
            return;
        }
        let Some(doc) = self.doc.as_ref() else { return };
        if self.classic.priority_by == Priority::Circle && self.cursor_in_view {
            if let Some(c) = self.cursor {
                x.brush = Some(crate::render::Brush { centre: c.truncate(), radius: self.classic.priority_radius as f32, color: [1.0, 1.0, 1.0, 1.0] });
            }
        }
        let size = (cam.distance * 0.006).clamp(DISC, 6.0) as f32;
        let details = crate::detail::of_map(doc);
        for (k, t) in &doc.tiles {
            let org = tile_origin(*k);
            if !roads::tile_near(org, tile_size(), self.classic.centre, 350.0) {
                continue;
            }
            for o in &t.tile.objects {
                let color = match details.get(&o.id).copied().unwrap_or(0) {
                    0 => continue,
                    1 => [1.0, 0.8, 0.2, 0.85],
                    _ => [0.95, 0.3, 0.25, 0.85],
                };
                let p = org + DVec2::new(o.pos[0], o.pos[1]);
                disc(&mut x.overlay, cam, p.extend(doc.ground(p) + 0.4), size, color);
            }
        }
    }

    // ------------------------------------------------------------------ heights

    /// "Move Splines and Objects with abs height on ground": while the selection is moved,
    /// those of it at an absolute height rise and fall with the ground under them.
    pub(super) fn classic_keep_over_ground(&mut self) {
        let moving = self.classic.options.abs_on_ground && !self.classic_holding() && self.history.is_open() && (self.grab.is_some() || self.drag != Drag::None);
        if !moving {
            self.classic.was.clear();
            return;
        }
        let mut now: Vec<(i64, DVec2)> = Vec::new();
        for s in self.selection() {
            let Some(doc) = self.doc.as_mut() else { return };
            let (k, id, pos) = match s {
                Sel::Object(k, id) => {
                    let Some(o) = doc.object(k, id) else { continue };
                    if !self.known_helpers.get(&o.file.to_lowercase()).is_some_and(|h| h.0) {
                        continue;
                    }
                    (k, id, o.pos)
                }
                Sel::Spline(k, id) => match doc.spline(k, id) {
                    Some(s) => (k, id, s.pos),
                    None => continue,
                },
                Sel::Attached(..) => continue,
            };
            let at = tile_origin(k) + DVec2::new(pos[0], pos[1]);
            now.push((id, at));
            let Some((_, was)) = self.classic.was.iter().find(|w| w.0 == id) else { continue };
            let up = doc.ground(at) - doc.ground(*was);
            if up.abs() < 1e-6 {
                continue;
            }
            self.history.touch_tile(doc, k);
            let Some(t) = doc.tiles.get_mut(&k) else { continue };
            if let Some(o) = t.tile.objects.iter_mut().find(|o| o.id == id) {
                o.pos[2] += up;
            }
            if let Some(s) = t.tile.splines.iter_mut().find(|s| s.id == id && !s.deleted) {
                s.pos[2] += up;
            }
            t.touch_content();
        }
        self.classic.was = now;
    }
}

/// Where a spline must start, and how it must point, for its end to be at `to` where the way
/// out of what is there is `out`.
fn by_its_end(s: &MapSpline, to: DVec3, out: f64) -> (DVec3, f64) {
    let c = omsi_geometry::SplineCurve::from_map(&MapSpline { pos: [0.0; 3], heading: 0.0, ..s.clone() }, DVec2::ZERO);
    let heading = roads::norm_deg(out + 180.0 - c.heading_at(s.length));
    let away = selection::turn_point(c.end_point().truncate(), DVec2::ZERO, heading);
    ((to.truncate() - away).extend(to.z - c.end_point().z), heading)
}
