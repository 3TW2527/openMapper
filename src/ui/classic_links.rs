//! OMSI classic's Station Links tab: the ways between two stops that buses drive by
//! (`TTData/StnLinks.cfg`), made and changed by hand: the start and end stop clicked, then
//! the paths between them.

use super::classic_panel::listed;
use super::*;
use crate::doc::TileKey;
use crate::render::FrameExtras;
use crate::timetable::network::{Files, Network};
use crate::timetable::route::{self, sig3, Ways};
use crate::timetable::{self, way};
use glam::DVec3;
use omsi_timetable::{StnLink, StnLinkEntry, TrackEntry};

/// How near a click must be to a stop, and to a path (m).
const STOP_REACH: f64 = 12.0;
const PATH_REACH: f64 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    None,
    Start,
    End,
    Paths,
}

/// The link being worked on: it is in the map once it has both stops and a path.
#[derive(Clone, Default)]
struct Draft {
    /// The stops of the link in the map it stands for (None: a new one).
    was: Option<(i64, i64)>,
    from: i64,
    to: i64,
    lanes: Vec<usize>,
    /// What is wrong with it, to be shown.
    trouble: Option<String>,
}

#[derive(Default)]
pub struct LinksTab {
    /// Where the map's files are found (set by the app).
    pub roots: Vec<PathBuf>,
    files: Option<Files>,
    net: Option<Network>,
    key: u64,
    built: Option<std::time::Instant>,
    filter: String,
    mode: Mode,
    draft: Option<Draft>,
    /// The timetable the draft was read from (undo changes it).
    edit: u64,
}

/// A link's paths as the network has them (None: one that is not on the map).
fn lanes_of(net: &Network, l: &StnLink, order: &[TileKey]) -> Vec<Option<usize>> {
    // (a track's entries have OMSI's own path number before the length; a link's do not)
    let e: Vec<TrackEntry> = l.entries.iter().map(|e| TrackEntry { values: vec![e.values[0], e.values[1], e.values[2], 0.0, e.values[3], 0.0] }).collect();
    way::lanes_of_track(net, &e, order)
}

/// What is wrong with a link, if anything.
fn trouble(net: &Network, doc: &crate::doc::Document, files: &mut Files, l: &StnLink) -> Option<String> {
    let stops = [timetable::stop_world(doc, files, l.from_id), timetable::stop_world(doc, files, l.to_id)];
    if stops.iter().any(|s| s.is_none()) {
        return Some(tr("One of its stops is not on the map", "Одной из её остановок нет на карте").into());
    }
    if l.entries.is_empty() {
        return Some(tr("It has no paths", "В ней нет путей").into());
    }
    let lanes = lanes_of(net, l, &doc.order);
    if let Some(i) = lanes.iter().position(|x| x.is_none()) {
        return Some(format!("{} {}", tr("Not on the map: path segment", "Нет на карте: участок"), i + 1));
    }
    let lanes: Vec<usize> = lanes.into_iter().flatten().collect();
    if let Some((i, m)) = way::gaps(net, &lanes).first() {
        return Some(format!("{} {} ({m:.1} m)", tr("The paths do not join after segment", "Пути не сходятся после участка"), i + 1));
    }
    let r = way::along(net, &lanes, &stops, doc.global.left_hand_traffic);
    (r.stops.len() != 2).then(|| tr("Its paths do not pass both stops", "Её пути не проходят мимо обеих остановок").into())
}

impl Draft {
    fn of(net: &Network, doc: &crate::doc::Document, files: &mut Files, l: &StnLink) -> Draft {
        Draft { was: Some((l.from_id, l.to_id)), from: l.from_id, to: l.to_id, lanes: lanes_of(net, l, &doc.order).into_iter().flatten().collect(), trouble: trouble(net, doc, files, l) }
    }

    /// The link as the file has it.
    fn link(&mut self, net: &Network, doc: &crate::doc::Document, files: &mut Files) -> Option<StnLink> {
        if self.from == 0 || self.to == 0 || self.lanes.is_empty() {
            return None;
        }
        let ids = [self.from, self.to];
        let pos: Vec<Option<DVec3>> = ids.iter().map(|id| timetable::stop_world(doc, files, *id)).collect();
        let r = way::along(net, &self.lanes, &pos, doc.global.left_hand_traffic);
        let made = if r.stops.len() == 2 { r.links(net, &doc.order, &ids).into_iter().next() } else { None };
        // (paths that do not reach the stops yet are kept as they are, to be gone on with)
        let l = made.unwrap_or_else(|| {
            let entries: Vec<StnLinkEntry> = r.track(net, &doc.order).iter().map(|e| StnLinkEntry { values: [e.values[0], e.values[1], e.values[2], e.values[4], -1.0, 0.0, 0.0] }).collect();
            StnLink { length: sig3(self.lanes.iter().map(|l| net.lanes[*l].length()).sum()), from_id: self.from, to_id: self.to, params: [0.0, 0.0, 0.0, 0.0, 0.0, entries.len().saturating_sub(1) as f64], entries }
        });
        self.trouble = trouble(net, doc, files, &l);
        Some(l)
    }
}

impl LinksTab {
    /// The map's paths, read again (at most once a second) when its tiles changed.
    fn ensure(&mut self, ed: &Editor) -> bool {
        use std::hash::{Hash, Hasher};
        let Some(doc) = ed.doc.as_ref() else { return false };
        if self.roots.is_empty() {
            return false;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        doc.dir.hash(&mut h);
        doc.order.hash(&mut h);
        for (k, t) in &doc.tiles {
            (k, t.content_rev).hash(&mut h);
        }
        let key = h.finish();
        if self.net.is_some() && (key == self.key || self.built.is_some_and(|t| t.elapsed().as_secs_f32() < 1.0)) {
            return true;
        }
        let files = self.files.get_or_insert_with(|| Files::new(self.roots.clone()));
        self.net = Some(Network::build(doc, files));
        self.key = key;
        self.built = Some(std::time::Instant::now());
        self.edit = 0;
        true
    }

    /// A click in the view, given to what the tab waits for.
    fn click(&mut self, ed: &mut Editor) {
        let Some((hit, at)) = ed.classic.clicked.take() else { return };
        let (Some(net), Some(files), Some(doc)) = (&self.net, self.files.as_mut(), ed.doc.as_mut()) else { return };
        let Some(d) = self.draft.as_mut() else { return };
        match self.mode {
            Mode::None => return,
            Mode::Start | Mode::End => {
                let on = match hit {
                    Some(Sel::Object(_, id) | Sel::Attached(_, id)) if net.stops.iter().any(|s| s.1 == id) => Some(id),
                    _ => at.and_then(|p| net.stops.iter().map(|s| (s.1, (s.2 - p).truncate().length())).filter(|s| s.1 < STOP_REACH).min_by(|a, b| a.1.total_cmp(&b.1)).map(|s| s.0)),
                };
                let Some(id) = on else {
                    ed.toast(tr("No bus stop there: click one of the orange marks", "Здесь нет остановки: кликните по оранжевой метке"));
                    return;
                };
                if self.mode == Mode::Start {
                    d.from = id;
                    // (as the next click will want it)
                    self.mode = if d.to == 0 { Mode::End } else { Mode::None };
                } else {
                    d.to = id;
                    self.mode = if d.lanes.is_empty() { Mode::Paths } else { Mode::None };
                }
            }
            Mode::Paths => {
                let Some(p) = at else { return };
                let ray = ed.aim.unwrap_or((p + DVec3::Z * 200.0, -DVec3::Z));
                let ways = if d.lanes.first().is_some_and(|l| net.lanes[*l].rail) { Ways::Rail } else { Ways::Road };
                let found = way::lanes_under(net, ray, PATH_REACH, ways).first().copied().or_else(|| if d.lanes.is_empty() { way::lanes_under(net, ray, PATH_REACH, Ways::Rail).first().copied() } else { None });
                let Some(l) = found else {
                    ed.toast(tr("No path there: click a lane of a road", "Здесь нет пути: щёлкните полосу дороги"));
                    return;
                };
                d.lanes = way::with_lane(net, &d.lanes, l);
            }
        }
        store(net, files, doc, &mut ed.history, d);
        self.edit = doc.timetable.edit;
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, ed: &mut Editor, actions: &mut Vec<Action>) {
        if !self.ensure(ed) {
            ui.label(tr("The OMSI 2 folder is not known yet", "Папка OMSI 2 ещё не известна"));
            return;
        }
        self.click(ed);
        let (Some(net), Some(files)) = (&self.net, self.files.as_mut()) else { return };
        let Some(doc) = ed.doc.as_ref() else { return };
        // (undone, or changed in the timetable's window: the link is read again)
        if self.edit != doc.timetable.edit {
            self.edit = doc.timetable.edit;
            if let Some((a, b)) = self.draft.as_ref().and_then(|d| d.was) {
                self.draft = doc.timetable.links.iter().find(|l| (l.from_id, l.to_id) == (a, b)).map(|l| Draft::of(net, doc, files, l));
            }
        }
        ui.label("Filter Start Station");
        ui.add(egui::TextEdit::singleline(&mut self.filter).desired_width(f32::INFINITY));
        let f = self.filter.trim().to_lowercase();
        // (stop names once, not for each row)
        let names: HashMap<i64, String> = net.stops.iter().map(|s| s.1).chain(doc.timetable.links.iter().flat_map(|l| [l.from_id, l.to_id])).collect::<std::collections::HashSet<i64>>().into_iter().map(|id| (id, String::new())).collect();
        let names: HashMap<i64, String> = {
            let mut names = names;
            for t in doc.tiles.values() {
                for o in &t.tile.objects {
                    if let (Some(n), Some(l)) = (names.get_mut(&o.id), o.extra.first()) {
                        *n = l.trim().to_string();
                    }
                }
            }
            for (id, n) in names.iter_mut().filter(|n| n.1.is_empty()) {
                *n = doc.timetable.stop_name(*id).map(|s| s.trim().to_string()).unwrap_or_else(|| id.to_string());
            }
            names
        };
        let name = |id: i64| names.get(&id).cloned().unwrap_or_else(|| "-".into());
        let links = &doc.timetable.links;
        let shown: Vec<usize> = (0..links.len()).filter(|i| f.is_empty() || name(links[*i].from_id).to_lowercase().contains(&f)).collect();
        ui.label(RichText::new(format!("{} ({})", "Links already available:", shown.len())).strong());
        let now = self.draft.as_ref().and_then(|d| d.was);
        let mut open: Option<usize> = None;
        listed(ui, "classic links", shown.len(), 230.0, |ui, i| {
            let l = &links[shown[i]];
            if ui.add(egui::Button::selectable(now == Some((l.from_id, l.to_id)), format!("{} ==> {}", name(l.from_id), name(l.to_id))).truncate()).clicked() {
                open = Some(shown[i]);
            }
        });
        let (mut new, mut delete, mut next) = (false, false, false);
        ui.horizontal_wrapped(|ui| {
            new = ui.button("New").clicked();
            delete = ui.add_enabled(self.draft.is_some(), egui::Button::new(tr("Delete", "Удалить"))).clicked();
            next = ui.button("Search Next Erroneous").clicked();
        });
        if next {
            let at = now.and_then(|n| links.iter().position(|l| (l.from_id, l.to_id) == n)).map(|i| i + 1).unwrap_or(0);
            open = (0..links.len()).map(|i| (at + i) % links.len()).find(|i| trouble(net, doc, files, &links[*i]).is_some());
            if open.is_none() {
                ed.toasts.push(crate::editor::Toast { text: tr("No link has an error", "Ошибок в связях нет").into(), at: std::time::Instant::now(), error: false });
            }
        }
        if let Some(i) = open {
            let l = &links[i];
            self.draft = Some(Draft::of(net, doc, files, l));
            self.mode = Mode::None;
            if let Some(p) = timetable::stop_world(doc, files, l.from_id).or_else(|| timetable::stop_world(doc, files, l.to_id)) {
                actions.push(Action::LookAt(p.truncate()));
            }
        }
        if new {
            self.draft = Some(Draft::default());
            self.mode = Mode::Start;
        }
        let doc = ed.doc.as_mut().unwrap();
        if delete {
            if let Some(was) = self.draft.take().and_then(|d| d.was) {
                put(doc, &mut ed.history, tr("Delete station link", "Удаление связи остановок"), Some(was), None);
                self.edit = doc.timetable.edit;
            }
            self.mode = Mode::None;
        }
        let Some(d) = self.draft.as_mut() else {
            ui.add(egui::Label::new(RichText::new(tr("Choose a link above, or New: then click the start stop, the end stop and the paths between them in the view.", "Выберите связь выше или нажмите «Новая»: затем щёлкните в виде начальную остановку, конечную и пути между ними.")).small().color(pal().text_dim)).wrap());
            return;
        };
        ui.separator();
        let mut changed = false;
        for (mode, text, stop) in [(Mode::Start, "Set Start Station", Some(d.from)), (Mode::End, "Set End Station", Some(d.to)), (Mode::Paths, "Add Path Segments", None)] {
            ui.horizontal(|ui| {
                if radio(ui, self.mode == mode, text).clicked() {
                    self.mode = if self.mode == mode { Mode::None } else { mode };
                }
                if let Some(id) = stop {
                    ui.add(egui::Label::new(RichText::new(name(id)).strong()).truncate());
                }
            });
        }
        if ui.add_enabled(d.from != 0 && d.to != 0, egui::Button::new(tr("Find the way automatically", "Найти путь автоматически"))).clicked() {
            let pos: Vec<Option<DVec3>> = [d.from, d.to].iter().map(|id| timetable::stop_world(doc, files, *id)).collect();
            let r = route::find(net, &pos, doc.global.left_hand_traffic, None);
            if r.ok() {
                d.lanes = r.lanes;
                changed = true;
            } else {
                d.trouble = Some(tr("No way was found between the two stops", "Путь между остановками не найден").into());
            }
        }
        if let Some(t) = &d.trouble {
            ui.add(egui::Label::new(RichText::new(t).color(pal().warn)).wrap());
        }
        ui.label(RichText::new(format!("{} ({}, {:.0} m)", "Path Segments:", d.lanes.len(), d.lanes.iter().map(|l| net.lanes[*l].length()).sum::<f64>())).strong());
        let mut remove: Option<usize> = None;
        let lanes = d.lanes.clone();
        listed(ui, "classic link paths", lanes.len(), 220.0, |ui, i| {
            let l = &net.lanes[lanes[i]];
            ui.horizontal(|ui| {
                if small_button(ui, Icon::Delete, tr("Delete", "Удалить")) {
                    remove = Some(i);
                }
                if ui.add(egui::Button::selectable(false, format!("{}. {} {} · {} {} · {:.0} m", i + 1, if l.spline { tr("spline", "сплайн") } else { tr("object", "объект") }, l.key.id, tr("path", "путь"), l.key.path, l.length()))).clicked() {
                    actions.push(Action::LookAt(l.point_at(l.length() * 0.5).truncate()));
                }
            });
        });
        if let Some(i) = remove {
            d.lanes.remove(i);
            changed = true;
        }
        if changed {
            store(net, files, doc, &mut ed.history, d);
            self.edit = doc.timetable.edit;
        }
        ed.classic.wants_click = self.mode != Mode::None;
    }

    /// The link worked on, and the stops that can be clicked, drawn in the view.
    pub fn overlay(&self, ed: &Editor, cam: &crate::camera::Camera, x: &mut FrameExtras) {
        if !ed.classic.on || ed.classic.tab != crate::classic::Tab::StationLinks {
            return;
        }
        let Some(net) = &self.net else { return };
        let w = (cam.distance * 0.004).clamp(0.08, 6.0) as f32;
        let picking = matches!(self.mode, Mode::Start | Mode::End);
        for (_, id, p) in &net.stops {
            let c = match &self.draft {
                Some(d) if d.from == *id => [0.35, 0.85, 0.45, 0.95],
                Some(d) if d.to == *id => [0.95, 0.3, 0.25, 0.95],
                _ if picking => [0.96, 0.5, 0.19, 0.5],
                _ => continue,
            };
            crate::editor::disc(&mut x.overlay, cam, *p + DVec3::Z * 0.3, w * 7.0, c);
        }
        x.lanes_drawn |= self.mode == Mode::Paths;
        // (a path the net no longer has, until it is read again: left out)
        for l in self.draft.iter().flat_map(|d| &d.lanes).filter_map(|l| net.lanes.get(*l)) {
            for s in l.pts.windows(2) {
                crate::editor::line(&mut x.overlay, cam, s[0] + DVec3::Z * 0.45, s[1] + DVec3::Z * 0.45, w * 1.2, [0.25, 0.75, 1.0, 0.95]);
            }
        }
    }
}

/// The draft into the map, as one step.
fn store(net: &Network, files: &mut Files, doc: &mut crate::doc::Document, hist: &mut crate::history::History, d: &mut Draft) {
    let link = d.link(net, doc, files);
    // (a link whose last path is taken out is kept as a draft; the map's one goes)
    if link.is_none() && d.was.is_none() {
        return;
    }
    let was = d.was.take();
    d.was = link.as_ref().map(|l| (l.from_id, l.to_id));
    put(doc, hist, tr("Edit station link", "Правка связи остановок"), was, link);
}

fn put(doc: &mut crate::doc::Document, hist: &mut crate::history::History, label: &str, was: Option<(i64, i64)>, link: Option<StnLink>) {
    let before = doc.timetable.clone();
    doc.timetable.put_link(was, link);
    hist.push_snapshot(label, crate::history::Snapshot { timetable: Some(before), ..Default::default() });
}
