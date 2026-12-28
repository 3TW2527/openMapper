//! OMSI classic in the view (the mode's state is in `crate::classic`): the open tab says what
//! a click takes, a thing selected makes its type the current one, N puts a new one on the
//! mouse, a click or Enter leaves it there still selected, Ctrl docks a spline to a free end.

use super::*;
use crate::classic::{type_key, Dock, Held, Pick, Shape, Tab};
use crate::library::{Category, Kind};

/// How near the pointer (m) a free end must be for Ctrl to dock to it.
const DOCK_REACH: f64 = 10.0;

impl Editor {
    /// The open tab passes `s` by: splines while the Objects tab is open, objects while the
    /// Splines tab is, and always the thing on the mouse.
    pub(super) fn classic_passes_by(&self, s: Sel) -> bool {
        // (the dropper and "attach to spline" of openMapper's own menus take what they ask for)
        if !self.classic.on || self.tool != Tool::Select || self.sample.is_some() || self.editing_paths() {
            return false;
        }
        let id = match s {
            Sel::Object(_, id) | Sel::Spline(_, id) | Sel::Attached(_, id) => id,
        };
        if self.classic.held.is_some_and(|h| h.id == id) {
            return true;
        }
        let splines = match self.classic.pick {
            Some(Pick::NewParent | Pick::CompleteTo) => Some(true),
            Some(Pick::AlignTo(_) | Pick::AttachTo) => Some(false),
            None => self.classic.tab.takes(),
        };
        splines.is_some_and(|only| only != matches!(s, Sel::Spline(..)))
    }

    /// Something new is on the mouse.
    pub fn classic_holding(&self) -> bool {
        self.classic.on && self.classic.held.is_some()
    }

    /// Open a tab: the tool in hand goes with it.
    pub fn classic_open(&mut self, tab: Tab) {
        if self.classic_holding() {
            self.classic_drop();
        }
        self.classic.pick = None;
        self.classic.tab = tab;
        self.set_tool(match tab {
            Tab::Tile => Tool::Tiles,
            Tab::Terrain => Tool::Terrain,
            Tab::TrafficRules => Tool::Traffic,
            _ => Tool::Select,
        });
        // (what is selected stays only where the tab works on it)
        let keeps = match (tab.takes(), self.selected) {
            (Some(splines), Some(s)) => splines == matches!(s, Sel::Spline(..)),
            _ => true,
        };
        if !keeps {
            self.select(None);
            self.classic.last = None;
        }
        self.classic.reveal = true;
    }

    /// Once a frame: the selection's type becomes the current one, and what is on the mouse
    /// follows it.
    pub fn classic_tick(&mut self, assets: &mut Assets, lib: &Library) {
        if !self.classic.on {
            self.classic.held = None;
            return;
        }
        self.stop_both_sides = self.classic.options.both_sides;
        // (the tab the last session ended with: its tool with it)
        if self.classic.seen.is_none() && self.selected.is_none() {
            self.classic_open(self.classic.tab);
        }
        // (a tool chosen in openMapper's bar or by its key: the tab it belongs to comes up)
        let chosen = self.classic.seen.is_some_and(|(tool, tab)| tool != self.tool && tab == self.classic.tab);
        match self.tool {
            _ if !chosen => {}
            Tool::Tiles => self.classic.tab = Tab::Tile,
            Tool::Terrain | Tool::Paint => self.classic.tab = Tab::Terrain,
            Tool::Traffic => self.classic.tab = Tab::TrafficRules,
            Tool::Select if matches!(self.classic.tab, Tab::Tile | Tab::Terrain) => self.classic.tab = Tab::Objects,
            _ => {}
        }
        self.classic.seen = Some((self.tool, self.classic.tab));
        self.classic_note_types();
        self.classic_note_selection(lib);
        self.classic_follow(assets, lib);
        self.classic_keep_over_ground();
    }

    /// The types the map uses, for the lists (read again only between edits).
    fn classic_note_types(&mut self) {
        if self.history.is_open() {
            return;
        }
        let Some(doc) = self.doc.as_ref() else { return };
        let rev = doc.content_rev();
        if self.classic.used.rev == Some(rev) {
            return;
        }
        let used = &mut self.classic.used;
        used.rev = Some(rev);
        used.objects.clear();
        used.splines.clear();
        // (a map names the same few hundred files a hundred thousand times)
        let mut seen: std::collections::HashSet<&str> = Default::default();
        for t in doc.tiles.values() {
            for f in t.tile.objects.iter().chain(&t.tile.attach_objects).map(|o| o.file.as_str()).chain(t.tile.spline_attachments.iter().map(|a| a.file.as_str())) {
                if seen.insert(f) {
                    used.objects.insert(type_key(f));
                }
            }
            for s in t.tile.splines.iter().filter(|s| !s.deleted) {
                if seen.insert(&s.file) {
                    used.splines.insert(type_key(&s.file));
                }
            }
        }
    }

    /// A thing newly selected: its type (and a spline's shape) is what N makes next, also after
    /// it is let go.
    fn classic_note_selection(&mut self, lib: &Library) {
        if self.selected == self.classic.last {
            return;
        }
        self.classic.last = self.selected;
        self.classic_learn(lib);
    }

    fn classic_learn(&mut self, lib: &Library) {
        let (Some(sel), Some(doc)) = (self.selected, self.doc.as_ref()) else { return };
        let of_object = |file: &str| {
            // (a tree of another size is a copy of its type: the type is what is meant)
            let base = crate::scaled::base_of(file).0;
            let tree = lib.find(&base).is_some_and(|a| a.category == Category::Trees);
            type_key(if tree { &base } else { file })
        };
        match sel {
            Sel::Object(k, id) => {
                let Some(o) = selection::any_object(doc, k, id) else { return };
                self.object_type = Some(of_object(&o.file));
                self.classic.taken = self.object_type.clone();
            }
            Sel::Attached(k, id) => {
                let Some(a) = doc.attachment(k, id) else { return };
                self.object_type = Some(of_object(&a.file));
                self.classic.taken = self.object_type.clone();
            }
            Sel::Spline(k, id) => {
                let Some(s) = doc.spline(k, id) else { return };
                self.road_type = Some(type_key(&s.file));
                self.classic.shape = Shape { length: s.length, radius: s.radius, heading: s.heading, mirror: s.mirror };
            }
        }
        self.classic.reveal = true;
        // (found from a list or a search: the tab that works on it comes up)
        let spline = matches!(sel, Sel::Spline(..));
        if self.classic.tab.takes().is_some_and(|only| only != spline) {
            self.classic.tab = if spline { Tab::Splines } else { Tab::Objects };
        }
    }

    // ------------------------------------------------------------------ N

    /// N: a new object (or spline) of the current type on the mouse. With an object selected, a
    /// clone of it with all it was given; with a spline selected, a piece as long as it at its
    /// end. False when the key is not the mode's.
    pub fn classic_new(&mut self, lib: &Library) -> bool {
        if !self.classic.on || self.editing_paths() {
            return false;
        }
        if self.classic_holding() {
            return true;
        }
        match self.classic.tab {
            Tab::Objects => {
                if !self.classic_clone_object(lib) {
                    self.classic_new_object(lib);
                }
            }
            Tab::Splines => {
                if !self.continue_spline() {
                    self.classic_new_spline(lib);
                }
            }
            _ => self.toast(tr("N makes a new object in the Objects tab and a new spline in the Splines tab", "N создаёт объект на вкладке «Объекты» и сплайн на вкладке «Сплайны»")),
        }
        true
    }

    /// One of the types in the folder of `rel`, any of them (Random).
    fn classic_random(&mut self, lib: &Library, rel: &str) -> String {
        let Some(a) = lib.find(rel) else { return rel.to_string() };
        let all: Vec<&str> = lib.assets.iter().filter(|b| b.kind == a.kind && b.dir == a.dir).map(|b| b.rel.as_str()).collect();
        let i = (self.plant_rng.next() * all.len() as f64) as usize;
        all.get(i).map(|s| s.to_string()).unwrap_or_else(|| rel.to_string())
    }

    /// A clone of the selected object on the mouse: its turn, height, texts, links, rules,
    /// priority and what hangs on it. False: none is selected, another type was chosen since, or
    /// Random is to choose.
    fn classic_clone_object(&mut self, lib: &Library) -> bool {
        self.classic_note_selection(lib);
        let Some(sel @ (Sel::Object(_, source) | Sel::Attached(_, source))) = self.selected else { return false };
        if self.classic.options.random || self.object_type != self.classic.taken {
            return false;
        }
        let Some(doc) = self.doc.as_mut() else { return false };
        let clip = crate::clipboard::copy_one(doc, sel, |f| lib.find(f).is_some_and(|a| a.abs_height));
        if clip.is_empty() {
            return false;
        }
        if self.classic.surface.or(self.cursor).is_none() {
            self.toast(tr("Point at the ground where the object is to stand", "Укажите на землю, где должен стоять объект"));
            return true;
        }
        let tiles = crate::clipboard::tiles_touched(doc, &clip, clip.at.truncate());
        if tiles.is_empty() {
            self.error(tr("There is no tile here: add one with the Tiles tool", "Здесь нет тайла: добавьте его инструментом «Тайлы»"));
            return true;
        }
        let mark = self.history.mark();
        self.stop_twin = None;
        self.history.begin(tr("Place object", "Установка объекта"));
        for k in &tiles {
            self.history.touch_tile(doc, *k);
        }
        self.history.touch_global(doc);
        // (made where the first one stands: `classic_follow` measures its height there)
        let (made, ids) = crate::clipboard::paste_ids(doc, &clip, clip.at);
        for (old, new) in ids {
            let p = crate::detail::of(doc, old);
            if p > 0 {
                crate::detail::set(doc, &mut self.history, &[(tiles[0], new)], p);
            }
        }
        self.history.commit();
        let Some(&Sel::Object(k, id)) = made.first() else { return true };
        self.classic_hold(mark, Sel::Object(k, id), id);
        if let Some(h) = &mut self.classic.held {
            h.like = Some(source);
        }
        true
    }

    /// A new object of the current type with nothing taken from another one.
    fn classic_new_object(&mut self, lib: &Library) {
        let Some(chosen) = self.object_type.clone() else {
            self.toast(tr("Choose a type in the list, or click an object of it", "Выберите тип в списке или щёлкните объект этого типа"));
            return;
        };
        let Some(at) = self.classic.surface.or(self.cursor) else {
            self.toast(tr("Point at the ground where the object is to stand", "Укажите на землю, где должен стоять объект"));
            return;
        };
        let mark = self.history.mark();
        if self.classic.options.random {
            self.object_type = Some(self.classic_random(lib, &chosen));
        }
        self.stop_twin = None;
        self.ghost_pos = Some((at, 0.0));
        let made = self.place_object(lib, false);
        self.ghost_pos = None;
        self.object_type = Some(chosen);
        let Some(Sel::Object(k, id)) = made else { return };
        self.classic_hold(mark, Sel::Object(k, id), id);
    }

    fn classic_new_spline(&mut self, lib: &Library) {
        let Some(mut file) = self.road_type.clone() else {
            self.toast(tr("Choose a type in the list, or click a spline of it", "Выберите тип в списке или щёлкните сплайн этого типа"));
            return;
        };
        let Some(at) = self.classic.surface.or(self.cursor) else {
            self.toast(tr("Point at the ground where the spline is to start", "Укажите на землю, где должен начаться сплайн"));
            return;
        };
        if self.classic.options.random {
            file = self.classic_random(lib, &file);
        }
        let shape = self.classic.shape;
        let k = tile_of(at.truncate());
        let Some(doc) = self.doc.as_mut() else { return };
        if !doc.tiles.contains_key(&k) {
            self.error(tr("There is no tile here: add one with the Tiles tool", "Здесь нет тайла: добавьте его инструментом «Тайлы»"));
            return;
        }
        let mark = self.history.mark();
        self.history.begin(tr("New spline", "Новый сплайн"));
        self.history.touch_tile(doc, k);
        self.history.touch_global(doc);
        let id = doc.new_id();
        let org = tile_origin(k);
        let t = doc.tiles.get_mut(&k).unwrap();
        t.tile.splines.push(MapSpline {
            file,
            id,
            pos: [at.x - org.x, at.y - org.y, at.z],
            heading: shape.heading,
            length: if shape.length > 0.1 { shape.length } else { Shape::default().length },
            radius: shape.radius,
            mirror: shape.mirror,
            delta_h: Some(0.0),
            is_h: true,
            map_chain_offset: Some(0.0),
            ..Default::default()
        });
        t.touch_content();
        self.history.commit();
        self.classic_hold(mark, Sel::Spline(k, id), id);
    }

    fn classic_hold(&mut self, mark: u64, sel: Sel, id: i64) {
        self.set_tool(Tool::Select);
        self.select(Some(sel));
        // (it is of the current type already)
        self.classic.last = Some(sel);
        self.classic.taken = self.object_type.clone();
        self.classic.dock = None;
        self.classic.held = Some(Held { mark, id, follows: false, placed: false, like: None, lift: 0.0 });
    }

    // ------------------------------------------------------------------ on the mouse

    /// The surface under the pointer: the road or the crossing seen there, else the ground.
    fn classic_surface(&self, assets: &mut Assets) -> Option<DVec3> {
        let ground = self.cursor?;
        let Some((o, d)) = self.aim else { return Some(ground) };
        let limit = (ground - o).length() + 2.0;
        let held = self.classic.held.map(|h| h.id);
        Some(self.classic_met(assets, o, d, limit, [held, None]).unwrap_or(ground))
    }

    /// The first road or crossing the ray meets within `limit`, those of `skip` passed by.
    fn classic_met(&self, assets: &mut Assets, o: DVec3, d: DVec3, limit: f64, skip: [Option<i64>; 2]) -> Option<DVec3> {
        let doc = self.doc.as_ref()?;
        let dv = d.as_vec3();
        let mut best: Option<(f64, DVec3)> = None;
        let mut meet = |t: f64| {
            if t > 0.0 && t <= limit && best.is_none_or(|b| t < b.0) {
                best = Some((t, o + d * t));
            }
        };
        for (k, t) in doc.tiles.iter() {
            if !Self::ray_meets_tile(*k, Self::tile_overhang(t), o, d, limit) {
                continue;
            }
            let org = tile_origin(*k);
            // (a crossing is a road too; a house or a tree is not stood upon)
            for ob in t.tile.objects.iter().filter(|ob| !skip.contains(&Some(ob.id))) {
                if Self::object_off_ray(doc, o, dv, org, ob) {
                    continue;
                }
                let Some(m) = assets.object(&ob.file) else { continue };
                if m.technical || (m.helpers.is_empty() && !m.surface) {
                    continue;
                }
                let at = object_matrix(doc.object_world(*k, ob, m.abs_height) - o, ob.rot);
                if !omsi_geometry::ray_near_sphere(Vec3::ZERO, dv, at.transform_point3(m.centre()), m.radius().max(1.0)) {
                    continue;
                }
                if let Some(h) = m.parts.iter().filter_map(|p| omsi_geometry::ray_mesh(Vec3::ZERO, dv, &p.mesh, &at)).reduce(f32::min) {
                    meet(h as f64);
                }
            }
            if self.hide[2] {
                continue;
            }
            for s in t.tile.splines.iter().filter(|s| !s.deleted) {
                if Self::spline_off_ray(o, dv, org, s) {
                    continue;
                }
                let Some(m) = assets.spline(&s.file) else { continue };
                let (sx0, sx1, top, standing) = m.surface_span();
                if standing || m.is_ai_path() {
                    continue;
                }
                let (x0, x1) = if s.mirror { (-(sx1 as f64), -(sx0 as f64)) } else { (sx0 as f64, sx1 as f64) };
                let c = omsi_geometry::SplineCurve::from_map(s, org);
                let n = s.length.ceil().max(2.0) as usize;
                let lift = DVec3::Z * top as f64;
                let mut from = c.point_at(0.0) + lift;
                for i in 1..=n {
                    let to = c.point_at(s.length * i as f64 / n as f64) + lift;
                    if let Some((out, cross)) = ray_on_ribbon(o, d, from, to, x0, x1) {
                        if out <= 0.0 {
                            meet(cross);
                        }
                    }
                    from = to;
                }
            }
        }
        best.map(|b| b.1)
    }

    /// How far the clone `id` stands over the surface where it was made, beside `source`.
    fn classic_lift(&self, assets: &mut Assets, k: TileKey, id: i64, source: i64) -> f64 {
        let Some((doc, o)) = self.doc.as_ref().and_then(|d| Some((d, d.object(k, id)?))) else { return 0.0 };
        let abs = assets.object(&o.file).is_some_and(|m| m.abs_height);
        let p = doc.object_world(k, o, abs);
        let ground = doc.ground(p.truncate());
        // (from just over it: a bridge above is not what it stands on)
        let from = p.truncate().extend(p.z.max(ground) + 0.3);
        let met = self.classic_met(assets, from, DVec3::NEG_Z, from.z - ground, [Some(id), Some(source)]);
        let up = met.map_or(0.0, |m| m.z - ground);
        p.z - ground - if abs || up.abs() > 0.05 { up } else { 0.0 }
    }

    fn classic_follow(&mut self, assets: &mut Assets, lib: &Library) {
        if !matches!(self.classic.tab, Tab::Objects | Tab::Splines) {
            return;
        }
        self.classic.surface = self.classic_surface(assets);
        let Some(mut h) = self.classic.held else { return };
        if !h.follows {
            // (a plant's own size is still being made: its step closes first)
            if !self.scale_requests.is_empty() || self.history.is_open() {
                return;
            }
            self.history.begin(tr("Place", "Установка"));
            h.follows = true;
            if let (Some(source), Some(Sel::Object(k, id))) = (h.like.take(), self.selected) {
                h.lift = self.classic_lift(assets, k, id, source);
            }
            self.classic.held = Some(h);
        }
        // (undone, or another edit came between: it stands where it is)
        let there = self.selected.filter(|s| matches!(s, Sel::Object(_, id) | Sel::Spline(_, id) if *id == h.id));
        let (true, Some(sel), Some(at)) = (self.history.is_open(), there, self.classic.surface) else {
            if !self.history.is_open() || there.is_none() {
                self.classic.held = None;
            }
            return;
        };
        match sel {
            Sel::Object(k, id) => self.classic_carry_object(assets, lib, k, id, at),
            Sel::Spline(k, id) => self.classic_carry_spline(assets, k, id, at),
            Sel::Attached(..) => {}
        }
        self.classic.last = self.selected;
    }

    fn classic_carry_object(&mut self, assets: &mut Assets, lib: &Library, k: TileKey, id: i64, at: DVec3) {
        let p = self.snap_point(at.truncate());
        let (mut to, mut heading) = (p.extend(at.z), None);
        // (the switch "Align to road": where openMapper's own Objects tool would put it)
        if self.align_to_road {
            let file = self.doc.as_ref().and_then(|d| d.object(k, id)).map(|o| o.file.clone());
            let chosen = std::mem::replace(&mut self.object_type, file);
            self.place_heading = 0.0;
            self.plan_object(assets, lib);
            self.object_type = chosen;
            if let Some((q, h)) = self.ghost_pos.take() {
                // (away from any road it keeps its own turn)
                let aligned = self.align_guide.take().is_some() || self.road_under(assets, q.truncate()).is_some();
                if aligned {
                    to = q;
                    heading = Some(h);
                }
            }
        }
        let abs = self.doc.as_ref().and_then(|d| d.object(k, id)).and_then(|o| assets.object(&o.file)).is_some_and(|m| m.abs_height);
        let Some(doc) = self.doc.as_mut() else { return };
        let nk = tile_of(to.truncate());
        if !doc.tiles.contains_key(&nk) {
            return;
        }
        let up = to.z - doc.ground(to.truncate());
        let lift = self.classic.held.map_or(0.0, |h| h.lift);
        let z = lift + if abs { to.z } else if up.abs() > 0.05 { up } else { 0.0 };
        let org = tile_origin(k);
        let Some(o) = doc.object(k, id) else { return };
        let still = nk == k && (org + DVec2::new(o.pos[0], o.pos[1]) - to.truncate()).length() < 1e-6 && (o.pos[2] - z).abs() < 1e-6 && heading.is_none_or(|h| (h - o.rot[0]).abs() < 1e-6);
        if still {
            return;
        }
        self.history.touch_tile(doc, k);
        self.history.touch_tile(doc, nk);
        let Some(now) = selection::place_object_at(doc, k, id, to.truncate()) else { return };
        if let Some(o) = doc.object_mut(nk, id) {
            o.pos[2] = z;
            if let Some(h) = heading {
                o.rot[0] = roads::norm_deg(h);
            }
        }
        self.selected = Some(now);
    }

    fn classic_carry_spline(&mut self, assets: &mut Assets, k: TileKey, id: i64, at: DVec3) {
        let Some(s) = self.doc.as_ref().and_then(|d| d.spline(k, id)).cloned() else { return };
        // (Ctrl let go of a moment before the click: it stays docked until the pointer goes away)
        let stays = self.classic.dock.is_some() && self.classic.dock_at.distance(at.truncate()) < 3.0;
        let found = if self.ctrl_held || stays { self.classic_dock(assets, &s, at.truncate()) } else { None };
        if self.ctrl_held && found.is_some() {
            self.classic.dock_at = at.truncate();
        }
        let (start, heading, grade, dock) = match found {
            Some((p, h, g, d)) => (p, h, g, Some(d)),
            None => (self.snap_point(at.truncate()).extend(at.z), self.classic.shape.heading, 0.0, None),
        };
        self.classic.dock = dock;
        let Some(doc) = self.doc.as_mut() else { return };
        let nk = tile_of(start.truncate());
        if !doc.tiles.contains_key(&nk) {
            return;
        }
        let org = tile_origin(nk);
        let mut moved = s.clone();
        moved.pos = [start.x - org.x, start.y - org.y, start.z];
        moved.heading = roads::norm_deg(heading);
        moved.grad_start = grade;
        moved.grad_end = grade;
        moved.delta_h = Some(grade / 100.0 * s.length);
        if nk == k && moved.pos == s.pos && moved.heading == s.heading && moved.grad_start == s.grad_start {
            return;
        }
        self.history.touch_tile(doc, k);
        self.history.touch_tile(doc, nk);
        // (a spline is kept in the file of the tile it starts on)
        if let Some(t) = doc.tiles.get_mut(&k) {
            t.tile.splines.retain(|x| x.id != id);
            t.touch_content();
        }
        let t = doc.tiles.get_mut(&nk).unwrap();
        t.tile.splines.push(moved);
        t.touch_content();
        self.selected = Some(Sel::Spline(nk, id));
    }

    /// Where Ctrl puts the spline `s`: at the free end of a spline nearest `p`, or at a point
    /// of a crossing. Its start, its heading, its gradient (%) and what it is docked to.
    fn classic_dock(&self, assets: &mut Assets, s: &MapSpline, p: DVec2) -> Option<(DVec3, f64, f64, Dock)> {
        let doc = self.doc.as_ref()?;
        let mine = assets.spline(&s.file);
        let my_mid = mine.as_ref().map(|m| crate::end_snap::profile_middle(m, s.mirror)).unwrap_or(0.0);
        let my_road = mine.as_ref().is_some_and(|m| m.joinable());
        let by_end = self.classic.flip;
        // (how far it is, where the line goes, the way out of it, the climb out of it, what is there)
        let mut best: Option<(f64, DVec3, f64, f64, Option<(TileKey, i64, bool)>)> = None;
        for (k, t) in &doc.tiles {
            let org = tile_origin(*k);
            for x in t.tile.splines.iter().filter(|x| !x.deleted && x.id != s.id && (x.prev_id == 0 || x.next_id == 0)) {
                if !roads::can_reach(org + DVec2::new(x.pos[0], x.pos[1]), x.length, p, DOCK_REACH + 10.0) {
                    continue;
                }
                let model = assets.spline(&x.file);
                let mid = model.as_ref().map(|m| crate::end_snap::profile_middle(m, x.mirror)).unwrap_or(0.0);
                let same = x.file.eq_ignore_ascii_case(&s.file);
                let joined = same || (my_road && model.as_ref().is_some_and(|m| m.joinable()));
                let c = omsi_geometry::SplineCurve::from_map(x, org);
                for (free, at_end, q, along, climb) in [(x.prev_id == 0, false, c.point_at(0.0), c.heading_at(0.0), -c.slope_at(0.0)), (x.next_id == 0, true, c.end_point(), c.heading_at(x.length), c.slope_at(x.length))] {
                    if !free {
                        continue;
                    }
                    let out = roads::norm_deg(if at_end { along } else { along + 180.0 });
                    let (seen, line) = crate::end_snap::catch(q, along, out, mid, my_mid, !by_end, same);
                    let d = (seen.truncate() - p).length();
                    if d < DOCK_REACH && best.is_none_or(|b| d < b.0) {
                        best = Some((d, line, out, climb, joined.then_some((*k, x.id, at_end))));
                    }
                }
            }
            if !roads::tile_near(org, tile_size(), p, DOCK_REACH + roads::HELPER_REACH) {
                continue;
            }
            for o in &t.tile.objects {
                let Some(m) = assets.object(&o.file) else { continue };
                if m.helpers.is_empty() {
                    continue;
                }
                let world = doc.object_world(*k, o, m.abs_height);
                let turn = object_matrix(DVec3::ZERO, o.rot);
                for (h, _) in &m.helpers {
                    let q = world + turn.transform_point3(Vec3::new(h[0], h[1], h[2])).as_dvec3();
                    let d = (q.truncate() - p).length();
                    // (a spline's end lying there is the one to dock to)
                    if d < DOCK_REACH && best.is_none_or(|b| d < b.0 - 0.6) {
                        best = Some((d, q, roads::norm_deg(h[3] as f64 + o.rot[0]), 0.0, None));
                    }
                }
            }
        }
        let (_, line, out, climb, spline) = best?;
        let dock = Dock { spline, by_end, slope: climb };
        if !by_end {
            return Some((line, out, climb * 100.0, dock));
        }
        // (its end there: it runs into the other one, so it starts its own length away)
        let flat = MapSpline { pos: [0.0; 3], heading: 0.0, grad_start: 0.0, grad_end: 0.0, delta_h: Some(0.0), ..s.clone() };
        let c = omsi_geometry::SplineCurve::from_map(&flat, DVec2::ZERO);
        let heading = roads::norm_deg(out + 180.0 - c.heading_at(s.length));
        let away = selection::turn_point(c.end_point().truncate(), DVec2::ZERO, heading);
        let grade = -climb * 100.0;
        let start = line.truncate() - away;
        Some((start.extend(line.z - grade / 100.0 * s.length), heading, grade, dock))
    }

    /// F9: the other end of the spline on the mouse is the one Ctrl docks.
    pub fn classic_flip(&mut self) {
        self.classic.flip = !self.classic.flip;
        self.toast(if self.classic.flip { tr("Ctrl docks the end of the spline", "Ctrl пристыковывает конец сплайна") } else { tr("Ctrl docks the start of the spline", "Ctrl пристыковывает начало сплайна") });
    }

    /// The new thing is left where it is (a click, Enter), still selected; making and placing
    /// it are one undo step.
    pub fn classic_drop(&mut self) -> bool {
        let Some(h) = self.classic.held.take() else { return false };
        let spline = matches!(self.selected, Some(Sel::Spline(..)));
        if h.follows && self.history.is_open() {
            self.classic_link_dock();
            self.classic_put_twin();
            self.ground_to_selection();
        }
        self.classic.dock = None;
        if self.scale_requests.is_empty() {
            self.history.merge_since(h.mark, if spline { tr("New spline", "Новый сплайн") } else { tr("Place object", "Установка объекта") });
        }
        // (its place among the things noted: the next one takes after it)
        if let (Some(Sel::Spline(k, id)), Some(doc)) = (self.selected, self.doc.as_ref()) {
            if let Some(s) = doc.spline(k, id) {
                self.classic.shape.heading = s.heading;
            }
        }
        true
    }

    /// The docked spline and the one it is docked to name each other.
    fn classic_link_dock(&mut self) {
        let (Some(Dock { spline: Some((ok, oid, at_end)), by_end, .. }), Some(Sel::Spline(k, id))) = (self.classic.dock, self.selected) else { return };
        let Some(doc) = self.doc.as_mut() else { return };
        let Some(other) = doc.spline(ok, oid).cloned() else { return };
        self.history.touch_tile(doc, ok);
        self.history.touch_tile(doc, k);
        if let Some(t) = doc.tiles.get_mut(&ok) {
            if let Some(o) = t.tile.splines.iter_mut().find(|x| x.id == oid && !x.deleted) {
                if at_end { o.next_id = id } else { o.prev_id = id }
            }
            t.touch_content();
        }
        if let Some(t) = doc.tiles.get_mut(&k) {
            if let Some(s) = t.tile.splines.iter_mut().find(|x| x.id == id && !x.deleted) {
                if by_end { s.next_id = oid } else { s.prev_id = oid }
                // (its textures go on where the other's leave off)
                if at_end && !by_end {
                    s.tex_offset = other.tex_offset + other.length;
                    s.map_chain_offset = other.map_chain_offset.map(|c| c + other.length);
                }
            }
            t.touch_content();
        }
    }

    /// The bus stop across the road, when that switch is on (`plan_object` found its place).
    fn classic_put_twin(&mut self) {
        let Some((at, heading)) = self.stop_twin.take().filter(|_| self.stop_both_sides) else { return };
        let (Some(Sel::Object(k, id)), Some(doc)) = (self.selected, self.doc.as_mut()) else { return };
        let nk = tile_of(at.truncate());
        let Some(o) = doc.object(k, id).cloned().filter(|_| doc.tiles.contains_key(&nk)) else { return };
        self.history.touch_tile(doc, nk);
        self.history.touch_global(doc);
        let org = tile_origin(nk);
        let twin = MapObject { id: doc.new_id(), pos: [at.x - org.x, at.y - org.y, 0.0], rot: [heading, 0.0, 0.0], ..o };
        let t = doc.tiles.get_mut(&nk).unwrap();
        t.tile.objects.push(twin);
        t.touch_content();
    }

    /// The new thing is taken away again (Esc, a right click), and nothing of it is kept.
    pub fn classic_cancel(&mut self) -> bool {
        let Some(h) = self.classic.held.take() else { return false };
        self.scale_requests.clear();
        self.classic.dock = None;
        self.stop_twin = None;
        if let Some(doc) = self.doc.as_mut() {
            self.history.take_back(doc, h.mark);
        }
        self.select(None);
        self.classic.last = None;
        true
    }

    /// A right click without a drag: what is going on is called off; else true, the view is to
    /// go there. Unlike openMapper's own it neither selects nor takes anything away.
    pub fn classic_right_click(&mut self) -> bool {
        if self.classic_cancel() || self.classic.pick.take().is_some() {
            return false;
        }
        let busy = self.cutting || self.ruler.is_some() || self.sample.is_some() || self.vertex_snap.is_some() || self.edge_snap.is_some() || self.placing.is_some() || self.road_start.is_some() || self.ramp_start.is_some() || !self.water_pts.is_empty() || !self.plant_outline.is_empty();
        if busy {
            return self.right_click();
        }
        true
    }

    /// The type the current one is changed to, by a click in the list: with things of that
    /// kind selected they become ones of it, as in OMSI 2's editor.
    pub fn classic_choose(&mut self, kind: Kind, rel: &str) {
        let rel = type_key(rel);
        let spline = kind == Kind::Spline;
        let any = self.selection().iter().any(|s| matches!(s, Sel::Spline(..)) == spline);
        if spline {
            self.road_type = Some(rel.clone());
            if any {
                self.retype_splines(&rel);
            }
        } else {
            self.object_type = Some(rel.clone());
            if any {
                self.replace_selected_objects(&rel);
                self.classic.taken = Some(rel);
            }
        }
    }
}
