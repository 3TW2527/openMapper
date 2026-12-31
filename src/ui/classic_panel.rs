//! OMSI classic's panel: the tabs of OMSI 2's editor under their own names, each with the
//! lists, numbers and buttons its users look for there. What openMapper does better or by
//! itself is in the tab it belongs to, under a line of its own ("More", the switches).

// (what OMSI 2's editor has a name for is called that in every language: the names are what
// its users look for)

use super::classic_links::LinksTab;
use super::*;
use crate::classic::{type_key, Pick, Priority, Tab};
use crate::doc::{tile_origin, TileKey};
use crate::editor::classic_edit::{bend_angle, ObjectField, SplineField};

/// A number typed and not yet applied (Enter does it), as OMSI 2's editor shows it.
const TYPED: Color32 = Color32::from_rgb(64, 150, 255);

/// What the panel keeps between frames.
#[derive(Default)]
pub struct ClassicPanel {
    pub links: LinksTab,
    object_filter: String,
    spline_filter: String,
    /// The lists of everything on the current tile, cut down to this text.
    tile_filter: String,
    objects: TypeList,
    splines: TypeList,
    trip_filter: String,
    /// The map's chrono scenarios: name, first and last day (read when the tab is opened).
    chrono: Option<(PathBuf, Vec<(String, i32, i32)>)>,
}

/// A type list as it is drawn, made again only when what it shows changed.
#[derive(Default)]
struct TypeList {
    key: Option<TypesKey>,
    /// Folder, and its types: (name, file).
    dirs: Vec<(String, Vec<(String, String)>)>,
    count: usize,
}

#[derive(PartialEq, Clone)]
struct TypesKey {
    rev: Option<u64>,
    loaded: usize,
    assets: usize,
    all: bool,
    filter: String,
}

impl TypeList {
    fn refresh(&mut self, ed: &Editor, lib: &Library, kind: Kind, filter: &str) {
        let c = &ed.classic;
        let (used, loaded) = if kind == Kind::Spline { (&c.used.splines, &c.loaded_splines) } else { (&c.used.objects, &c.loaded_objects) };
        let key = TypesKey { rev: c.used.rev, loaded: loaded.len(), assets: lib.assets.len(), all: c.options.all_types, filter: filter.trim().to_lowercase() };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let mut dirs: std::collections::BTreeMap<String, Vec<(String, String)>> = Default::default();
        let mut seen: std::collections::HashSet<String> = Default::default();
        let mut add = |rel: &str, a: Option<&crate::library::Asset>| {
            if !seen.insert(rel.to_lowercase()) {
                return;
            }
            if !key.filter.is_empty() && !rel.to_lowercase().contains(&key.filter) && !a.is_some_and(|a| a.name.to_lowercase().contains(&key.filter)) {
                return;
            }
            let (dir, file) = rel.rsplit_once('\\').unwrap_or(("", rel));
            let dir = dir.split_once('\\').map(|d| d.1).unwrap_or("");
            dirs.entry(dir.to_string()).or_default().push((file.to_string(), rel.to_string()));
        };
        if key.all {
            for a in lib.assets.iter().filter(|a| a.kind == kind) {
                add(&type_key(&a.rel), Some(a));
            }
        }
        for rel in used.iter().chain(loaded) {
            add(rel, lib.find(rel));
        }
        self.dirs = dirs.into_iter().collect();
        self.dirs.sort_by_key(|d| d.0.to_lowercase());
        for d in &mut self.dirs {
            d.1.sort_by_key(|t| t.0.to_lowercase());
        }
        self.count = self.dirs.iter().map(|d| d.1.len()).sum();
        self.key = Some(key);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn classic_panel(ui: &mut egui::Ui, st: &mut UiState, ed: &mut Editor, lib: &Library, swatches: &HashMap<String, egui::TextureHandle>, wanted_swatches: &mut Vec<String>, tt: &mut crate::ui_timetable::TimetableUi, actions: &mut Vec<Action>) {
    Frame::new().inner_margin(Margin::symmetric(6, 4)).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
        ui.horizontal_wrapped(|ui| {
            for t in Tab::ALL {
                if ui.add(egui::Button::new(t.label()).selected(ed.classic.tab == t)).clicked() {
                    ed.classic_open(t);
                }
            }
        });
    });
    ui.separator();
    // (the state is taken out while the tab is drawn: openMapper's own panels want the rest)
    let mut p = std::mem::take(&mut st.classic);
    ed.classic.wants_click = false;
    match ed.classic.tab {
        Tab::Objects => types_tab(ui, st, &mut p, ed, lib, Kind::Object, actions),
        Tab::Splines => types_tab(ui, st, &mut p, ed, lib, Kind::Spline, actions),
        tab => {
            egui::ScrollArea::vertical().id_salt(("classic tab", tab)).auto_shrink([false, false]).show(ui, |ui| {
                Frame::new().inner_margin(Margin::same(8)).show(ui, |ui| match tab {
                    Tab::Tile => tile_tab(ui, st, ed, actions),
                    Tab::Terrain => terrain_tab(ui, st, ed, swatches, wanted_swatches, actions),
                    Tab::TrafficRules => {
                        let presets = st.rule_presets.clone();
                        if crate::ui_traffic_rules::panel(ui, ed, lib, &presets, actions) {
                            st.check.open = true;
                            st.check.issues = None;
                        }
                    }
                    Tab::TracksTrips if tt.panel(ui, ed, actions) => {}
                    Tab::TracksTrips => trips_tab(ui, st, &mut p, ed, actions),
                    Tab::StationLinks => p.links.show(ui, ed, actions),
                    Tab::SplineExport => export_tab(ui, ed, actions),
                    Tab::SignalRoutes => signals_tab(ui, ed, lib, actions),
                    Tab::Priority => priority_tab(ui, ed),
                    Tab::Chrono => chrono_tab(ui, &mut p, ed, actions),
                    Tab::Objects | Tab::Splines => {}
                });
            });
        }
    }
    st.classic = p;
}

// ---------------------------------------------------------------------- numbers

fn number(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') { s.trim_start_matches('-').to_string() } else { s }
}

fn parse_number(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A number field as OMSI 2's editor has them: what is typed is blue and changes nothing until
/// Enter; Esc puts the old value back. The new value, once.
fn typed(ui: &mut egui::Ui, id: Id, value: f64, decimals: usize) -> Option<f64> {
    let kept: Option<String> = ui.data(|d| d.get_temp(id));
    let mut text = kept.clone().unwrap_or_else(|| number(value, decimals));
    let color = if kept.is_some() { TYPED } else { pal().text };
    let r = ui.add_sized([68.0, ui.spacing().interact_size.y], egui::TextEdit::singleline(&mut text).id(id.with("field")).text_color(color));
    if r.changed() {
        ui.data_mut(|d| d.insert_temp(id, text.clone()));
    }
    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    if !(r.lost_focus() || r.has_focus()) || !(enter || esc) {
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    if esc || kept.is_none() {
        return None;
    }
    parse_number(&text)
}

/// A named number field in a grid of two columns of them.
fn field(ui: &mut egui::Ui, key: Id, name: &str, value: f64, decimals: usize) -> Option<f64> {
    ui.label(RichText::new(name).color(pal().text_dim));
    typed(ui, key.with(name), value, decimals)
}

// ---------------------------------------------------------------------- Objects, Splines

/// The current tile's place in the map's list and its key.
fn current_tile(ed: &Editor) -> (TileKey, Option<usize>) {
    let k = crate::doc::tile_of(ed.classic.centre);
    (k, ed.doc.as_ref().and_then(|d| d.order.iter().position(|t| *t == k)))
}

fn types_tab(ui: &mut egui::Ui, st: &mut UiState, p: &mut ClassicPanel, ed: &mut Editor, lib: &Library, kind: Kind, actions: &mut Vec<Action>) {
    let spline = kind == Kind::Spline;
    let height = ui.available_height();
    Frame::new().inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| {
        on_tile(ui, p, ed, lib, spline, actions);
        ui.add_space(2.0);
        ui.label(RichText::new(if spline { "Actual Spline Types:" } else { "Actual Object Types:" }).strong());
        let filter = if spline { &mut p.spline_filter } else { &mut p.object_filter };
        ui.add(egui::TextEdit::singleline(filter).hint_text(tr("Filter", "Фильтр")).desired_width(f32::INFINITY));
        let list = if spline { &mut p.splines } else { &mut p.objects };
        let filter = filter.clone();
        list.refresh(ed, lib, kind, &filter);
        Frame::new().fill(pal().field).stroke(Stroke::new(1.0, pal().border)).inner_margin(Margin::same(3)).show(ui, |ui| {
            let h = (height * 0.34).clamp(110.0, 420.0);
            ui.set_width(ui.available_width());
            egui::ScrollArea::both().id_salt(("classic types", spline)).max_height(h).min_scrolled_height(h).auto_shrink([false, false]).show(ui, |ui| type_tree(ui, st, ed, list, kind));
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Load...").on_hover_text(tr("Choose type files to add to this list", "Выбрать файлы типов для этого списка")).clicked() {
                actions.push(Action::ClassicLoad { spline, directory: false });
            }
            if ui.button("Load directory!").on_hover_text(tr("Every type of a folder", "Все типы папки")).clicked() {
                actions.push(Action::ClassicLoad { spline, directory: true });
            }
            if ui.button(tr("Load everything", "Загрузить всё")).on_hover_text(tr("Every type installed, until the program is closed", "Все установленные типы, до закрытия программы")).clicked() {
                let all = lib.assets.iter().filter(|a| a.kind == kind).map(|a| type_key(&a.rel));
                if spline { ed.classic.loaded_splines.extend(all) } else { ed.classic.loaded_objects.extend(all) }
            }
            check(ui, &mut ed.classic.options.random, "Random").on_hover_text(tr("N takes any type of the chosen one's folder", "N берёт любой тип из папки выбранного"));
            check(ui, &mut ed.classic.options.all_types, tr("Always everything", "Всегда всё")).on_hover_text(tr("The list shows every type installed. Off: those the map has and those loaded here", "Список показывает все установленные типы. Выключено: те, что есть на карте, и загруженные здесь"));
        });
    });
    ui.separator();
    egui::ScrollArea::vertical().id_salt(("classic properties", spline)).auto_shrink([false, false]).show(ui, |ui| {
        Frame::new().inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| match (ed.selected, ed.selection().len()) {
            (Some(Sel::Object(k, id)), 1) => object_numbers(ui, st, ed, k, id, actions),
            (Some(Sel::Attached(k, id)), 1) => attached_numbers(ui, ed, k, id),
            (Some(Sel::Spline(k, id)), 1) => spline_numbers(ui, ed, k, id),
            (Some(_), n) => {
                ui.label(format!("{} {n}", tr("Selected:", "Выбрано:")));
            }
            (None, _) => {
                let now = if spline { &ed.road_type } else { &ed.object_type };
                let name = now.as_deref().map(|t| t.rsplit('\\').next().unwrap_or(t)).unwrap_or("-");
                let text = format!("{} {name}", if spline { tr("Nothing selected. N makes a new spline:", "Ничего не выбрано. N создаёт сплайн:") } else { tr("Nothing selected. N makes a new object:", "Ничего не выбрано. N создаёт объект:") });
                ui.add(egui::Label::new(RichText::new(text).color(pal().text_dim)).wrap());
            }
        });
        Frame::new().inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| {
            egui::CollapsingHeader::new(tr("Done automatically", "Делается автоматически")).id_salt(("classic auto", spline)).default_open(false).show(ui, |ui| switches(ui, ed, spline));
        });
        if ed.selected.is_some() {
            egui::CollapsingHeader::new(tr("More (openMapper)", "Ещё (openMapper)")).id_salt("classic more").default_open(false).show(ui, |ui| {
                // (its own numbers can be wider than the panel: they scroll, the panel stays)
                egui::ScrollArea::horizontal().id_salt("classic more scroll").show(ui, |ui| properties(ui, st, ed, lib, actions));
            });
        }
        ed.end_panel_step_if_idle(ui.ctx());
    });
}

/// "All Objects on Tile Nr. …": everything of the kind on the tile in the middle of the view;
/// one chosen is selected and brought into view, wherever it lies.
fn on_tile(ui: &mut egui::Ui, p: &mut ClassicPanel, ed: &mut Editor, lib: &Library, spline: bool, actions: &mut Vec<Action>) {
    let (k, nr) = current_tile(ed);
    let title = if spline { "All Splines on Tile Nr." } else { "All Objects on Tile Nr." };
    ui.label(RichText::new(format!("{title} {} ({}, {})", nr.map(|n| n.to_string()).unwrap_or_else(|| "-".into()), k.0, k.1)).strong());
    let Some(t) = ed.doc.as_ref().and_then(|d| d.tiles.get(&k)) else {
        ui.label(RichText::new(tr("There is no tile here", "Здесь нет тайла")).color(pal().text_dim));
        return;
    };
    let count = if spline { t.tile.splines.iter().filter(|s| !s.deleted).count() } else { t.tile.objects.len() + t.tile.attach_objects.len() + t.tile.spline_attachments.len() };
    let short = |f: &str| f.rsplit(['\\', '/']).next().unwrap_or(f).to_string();
    let shown = match ed.selected {
        Some(Sel::Object(a, id)) if a == k => crate::selection::any_object(ed.doc.as_ref().unwrap(), a, id).map(|o| format!("{} ({id})", short(&o.file))),
        Some(Sel::Attached(a, id)) if a == k => ed.doc.as_ref().unwrap().attachment(a, id).map(|o| format!("{} ({id})", short(&o.file))),
        Some(Sel::Spline(a, id)) if a == k => ed.doc.as_ref().unwrap().spline(a, id).map(|o| format!("{} ({id})", short(&o.file))),
        _ => None,
    };
    let mut choose: Option<Sel> = None;
    egui::ComboBox::from_id_salt(("classic on tile", spline)).selected_text(shown.unwrap_or_else(|| format!("({count})"))).width(ui.available_width() - 8.0).height(420.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
        ui.set_min_width(300.0);
        ui.add(egui::TextEdit::singleline(&mut p.tile_filter).hint_text(tr("Filter", "Фильтр")).desired_width(f32::INFINITY));
        let f = p.tile_filter.trim().to_lowercase();
        // (made only while the list is open)
        let mut rows: Vec<(String, Sel)> = Vec::new();
        if spline {
            rows.extend(t.tile.splines.iter().filter(|s| !s.deleted).map(|s| (format!("{} ({}) {:.0} m", short(&s.file), s.id, s.length), Sel::Spline(k, s.id))));
        } else {
            let label = |file: &str, extra: &[String]| {
                let name = lib.find(file).map(|a| a.name.clone()).unwrap_or_default();
                let text = extra.iter().find(|x| !x.trim().is_empty()).filter(|x| x.parse::<f64>().is_err()).map(|x| format!(" \u{201c}{}\u{201d}", x.trim())).unwrap_or_default();
                format!("{}{}{text}", short(file), if name.is_empty() || name.eq_ignore_ascii_case(&short(file)) { String::new() } else { format!(" · {name}") })
            };
            rows.extend(t.tile.objects.iter().chain(&t.tile.attach_objects).map(|o| (format!("{} ({})", label(&o.file, &o.extra), o.id), Sel::Object(k, o.id))));
            rows.extend(t.tile.spline_attachments.iter().map(|a| (format!("{} ({})", label(&a.file, &a.strings), a.id), Sel::Attached(k, a.id))));
        }
        rows.retain(|r| f.is_empty() || r.0.to_lowercase().contains(&f));
        rows.sort_by_key(|r| r.0.to_lowercase());
        let h = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical().id_salt("classic on tile rows").max_height(380.0).auto_shrink([false, true]).show_rows(ui, h, rows.len(), |ui, range| {
            for (text, sel) in &rows[range] {
                if ui.add(egui::Button::selectable(ed.selected == Some(*sel), text).truncate()).clicked() {
                    choose = Some(*sel);
                    ui.close();
                }
            }
        });
    });
    if let Some(s) = choose {
        ed.set_tool(Tool::Select);
        ed.select(Some(s));
        actions.push(Action::FocusSelection);
    }
}

fn type_tree(ui: &mut egui::Ui, st: &mut UiState, ed: &mut Editor, list: &TypeList, kind: Kind) {
    if list.count == 0 {
        ui.label(RichText::new(tr("Nothing here: load types below", "Пусто: загрузите типы кнопками ниже")).color(pal().text_dim));
        return;
    }
    let now = if kind == Kind::Spline { ed.road_type.clone() } else { ed.object_type.clone() };
    let reveal = std::mem::take(&mut ed.classic.reveal);
    let filtered = list.key.as_ref().is_some_and(|k| !k.filter.is_empty());
    let mut choose: Option<String> = None;
    for (dir, types) in &list.dirs {
        let has = now.as_ref().is_some_and(|n| types.iter().any(|t| t.1.eq_ignore_ascii_case(n)));
        let open = if (reveal && has) || (filtered && list.count <= 300) { Some(true) } else { None };
        let title = if dir.is_empty() { "." } else { dir };
        egui::CollapsingHeader::new(title).id_salt((title, kind == Kind::Spline)).open(open).show(ui, |ui| {
            for (name, rel) in types {
                let on = now.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(rel));
                let r = ui.add(egui::Button::selectable(on, name).wrap_mode(egui::TextWrapMode::Extend));
                if on && reveal {
                    r.scroll_to_me(Some(Align::Center));
                }
                if r.hovered() {
                    st.status_help = Some(rel.clone());
                }
                if r.clicked() {
                    choose = Some(rel.clone());
                }
            }
        });
    }
    if let Some(rel) = choose {
        ed.classic_choose(kind, &rel);
    }
}

/// What openMapper can do by itself while things are placed and moved: off at first.
fn switches(ui: &mut egui::Ui, ed: &mut Editor, spline: bool) {
    ui.label(RichText::new(tr("Off: everything stays the way you put it.", "Выключено: всё остаётся так, как вы поставили.")).small().color(pal().text_dim));
    if spline {
        check(ui, &mut ed.auto_adapt, tr("Pieces joined to a spline follow it", "Соседние куски следуют за сплайном"));
        check(ui, &mut ed.auto_junctions, tr("Make a junction where roads cross", "Создавать перекрёсток на пересечении дорог"));
        check(ui, &mut ed.auto_switches, tr("Make a switch where tracks part", "Создавать стрелку там, где расходятся пути"));
        check(ui, &mut ed.auto_terrain, tr("The ground follows the spline", "Земля подстраивается под сплайн"));
    } else {
        check(ui, &mut ed.align_to_road, tr("Turn along the road beside it", "Поворачивать вдоль дороги рядом"));
        ui.add_enabled_ui(ed.align_to_road, |ui| {
            check(ui, &mut ed.classic.options.both_sides, tr("A bus stop on both sides of the road", "Остановка на обеих сторонах дороги"));
        });
        check(ui, &mut ed.classic.options.link_heads, tr("A signal head takes its light from the crossing beside it", "Светофор берёт сигнал от перекрёстка рядом"));
    }
    check(ui, &mut ed.classic.options.abs_on_ground, "Move Splines and Objects with abs height on ground");
}

fn object_numbers(ui: &mut egui::Ui, st: &mut UiState, ed: &mut Editor, k: TileKey, id: i64, actions: &mut Vec<Action>) {
    let Some(o) = ed.doc.as_ref().and_then(|d| crate::selection::any_object(d, k, id)).cloned() else { return };
    ui.label(RichText::new("Object Properties").strong());
    let key = Id::new(("classic object", id));
    let hung = o.parent_id.is_some();
    egui::Grid::new("classic object").num_columns(4).spacing(Vec2::new(6.0, 4.0)).show(ui, |ui| {
        let rows = [[("x", ObjectField::X, o.pos[0], 3), ("rot", ObjectField::Rot, o.rot[0], 3)], [("y", ObjectField::Y, o.pos[1], 3), ("Pitch", ObjectField::Pitch, o.rot[1], 3)], [("z", ObjectField::Z, o.pos[2], 3), ("Bank", ObjectField::Bank, o.rot[2], 3)]];
        for row in rows {
            for (name, f, v, d) in row {
                // (one hung on another stands at that one's point: it has no place of its own)
                let place = matches!(f, ObjectField::X | ObjectField::Y | ObjectField::Z);
                ui.add_enabled_ui(!(hung && place), |ui| ui.label(RichText::new(name).color(pal().text_dim)));
                ui.add_enabled_ui(!(hung && place), |ui| {
                    if let Some(v) = typed(ui, key.with(name), v, d) {
                        ed.classic_set_object(k, id, f, v);
                    }
                });
            }
            ui.end_row();
        }
        if hung {
            if let Some(v) = field(ui, key, "AttPntNr.", o.attach_index as f64, 0) {
                ed.classic_attach_point(k, id, v.max(0.0) as usize);
            }
            ui.end_row();
        }
    });
    labels(ui, st, ed, Sel::Object(k, id), &o.file, &o.extra);
    ui.horizontal_wrapped(|ui| {
        if !hung {
            if ui.add(egui::Button::new("Attach to Object...").selected(ed.classic.pick == Some(Pick::AttachTo))).clicked() {
                ed.classic_arm(Pick::AttachTo);
            }
            if ui.button("~ to Spline...").clicked() {
                ed.arm_attach(vec![(k, id)]);
            }
            if ui.button("Align Terrain").on_hover_text(tr("The ground under it made level at its height", "Земля под ним выравнивается по его высоте")).clicked() {
                ed.level_request = true;
            }
        }
        let armed = ed.link_pick == Some((k, id));
        if ui.add(egui::Button::new("Parent to...").selected(armed)).on_hover_text(tr("Click the object its lights and states come from (a signal head: its crossing)", "Щёлкните объект, от которого он берёт сигналы (для светофора: перекрёсток)")).clicked() {
            ed.link_pick = (!armed).then_some((k, id));
        }
    });
    after_buttons(ui, ed, actions);
}

fn attached_numbers(ui: &mut egui::Ui, ed: &mut Editor, k: TileKey, id: i64) {
    let Some(a) = ed.doc.as_ref().and_then(|d| d.attachment(k, id)).cloned() else { return };
    ui.label(RichText::new(tr("Object Properties (attached to a spline)", "Свойства объекта (на сплайне)")).strong());
    let key = Id::new(("classic attached", id));
    let mut set: Option<Box<dyn FnOnce(&mut omsi_map::SplineAttachment)>> = None;
    egui::Grid::new("classic attached").num_columns(4).spacing(Vec2::new(6.0, 4.0)).show(ui, |ui| {
        let rows = [("x", a.offset[0], 0usize), ("rot", a.rot[0], 3), ("y", a.offset[2], 2), ("Pitch", a.rot[1], 4), ("z", a.offset[1], 1), ("Bank", a.rot[2], 5)];
        for (i, (name, v, at)) in rows.into_iter().enumerate() {
            if let Some(v) = field(ui, key, name, v, 3) {
                set = Some(Box::new(move |a| if at < 3 { a.offset[at] = v } else { a.rot[at - 3] = v }));
            }
            if i % 2 == 1 {
                ui.end_row();
            }
        }
        if let Some(v) = field(ui, key, "Distance", a.interval, 3) {
            set = Some(Box::new(move |a| {
                if v <= 1e-6 {
                    a.interval = 0.0;
                    a.range = 0.0;
                } else if a.interval <= 1e-6 {
                    a.interval = v;
                    a.range = 0.0;
                } else {
                    crate::rows::set_interval(a, v);
                }
            }));
        }
        if let Some(v) = field(ui, key, "Range", a.range, 3) {
            set = Some(Box::new(move |a| a.range = v.max(0.0)));
        }
        ui.end_row();
        let count = if a.interval > 1e-6 { (a.range / a.interval + 1e-6).floor() + 1.0 } else { 1.0 };
        if let Some(v) = field(ui, key, "Count (~)", count, 0) {
            if a.interval > 1e-6 {
                set = Some(Box::new(move |a| a.range = (v.round().max(1.0) - 1.0) * a.interval));
            }
        }
        ui.end_row();
    });
    let mut tilt = a.tilt;
    if check(ui, &mut tilt, "Tangential to spline").changed() {
        set = Some(Box::new(move |a| a.tilt = tilt));
    }
    if let Some(f) = set {
        ed.edit_attachment(k, id, f);
    }
    if ui.button(tr("Detach", "Открепить")).clicked() {
        if let Err(e) = ed.detach_attachment(k, id) {
            if !e.is_empty() {
                ed.toast(e);
            }
        }
    }
}

/// Labels…: the texts an object shows, typed one by one.
fn labels(ui: &mut egui::Ui, st: &UiState, ed: &mut Editor, sel: Sel, file: &str, extra: &[String]) {
    let names: Vec<String> = st.obj_info.as_ref().filter(|i| i.file.eq_ignore_ascii_case(file)).map(|i| i.labels.clone()).unwrap_or_default();
    let n = extra.len().max(names.len());
    let (Sel::Object(k, id), true) = (sel, n > 0) else { return };
    egui::CollapsingHeader::new("Labels...").id_salt("classic labels").default_open(false).show(ui, |ui| {
        egui::Grid::new("classic labels").num_columns(2).show(ui, |ui| {
            for i in 0..n {
                let name = names.get(i).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("{} {}", tr("Text", "Текст"), i + 1));
                ui.label(RichText::new(name).color(pal().text_dim));
                let mut text = extra.get(i).cloned().unwrap_or_default();
                if ui.add(egui::TextEdit::singleline(&mut text).desired_width(180.0)).changed() {
                    ed.classic_set_label(k, id, i, text);
                }
                ui.end_row();
            }
        });
    });
}

fn after_buttons(ui: &mut egui::Ui, ed: &mut Editor, actions: &mut Vec<Action>) {
    ui.horizontal_wrapped(|ui| {
        if ui.button(tr("Go to", "Перейти")).clicked() {
            actions.push(Action::FocusSelection);
        }
        if ui.button(tr("Delete", "Удалить")).clicked() {
            ed.delete_selected();
        }
    });
}

fn spline_numbers(ui: &mut egui::Ui, ed: &mut Editor, k: TileKey, id: i64) {
    let Some(s) = ed.doc.as_ref().and_then(|d| d.spline(k, id)).cloned() else { return };
    ui.label(RichText::new("Spline Properties").strong());
    let key = Id::new(("classic spline", id));
    let curve = omsi_geometry::SplineCurve::from_map(&s, tile_origin(k));
    let rise = curve.end_point().z - curve.point_at(0.0).z;
    let mode = s.terrain_align.map(|v| v as u8).unwrap_or(s.terrain_align_flag as u8);
    egui::Grid::new("classic spline").num_columns(4).spacing(Vec2::new(6.0, 4.0)).show(ui, |ui| {
        let set = |ui: &mut egui::Ui, name: &str, f: SplineField, v: f64, ed: &mut Editor| {
            if let Some(v) = field(ui, key, name, v, 3) {
                ed.classic_set_spline(k, id, f, v);
            }
        };
        set(ui, "z", SplineField::Z, s.pos[2], ed);
        set(ui, "rot", SplineField::Rot, s.heading, ed);
        ui.end_row();
        set(ui, "Length", SplineField::Length, s.length, ed);
        set(ui, "Angle", SplineField::Angle, bend_angle(&s), ed);
        ui.end_row();
        set(ui, "Radius", SplineField::Radius, s.radius, ed);
        set(ui, "delta h =", SplineField::DeltaH, rise, ed);
        ui.end_row();
        for (name, at_end, v) in [("Gradient start %", false, s.grad_start), ("end %", true, s.grad_end)] {
            if let Some(v) = field(ui, key.with("gradient"), name, v, 3) {
                ed.set_spline_end(k, id, at_end, None, Some(v));
            }
        }
        ui.end_row();
        for (name, at_end, v) in [("Cant start %", false, s.cant_start), ("end %", true, s.cant_end)] {
            if let Some(v) = field(ui, key.with("cant"), name, v, 3) {
                ed.set_spline_cant(k, id, at_end, v);
            }
        }
        ui.end_row();
        if let Some(v) = field(ui, key, "Start Skew", s.skew_start, 3) {
            ed.set_spline_extra(k, id, v, s.skew_end, mode);
        }
        if let Some(v) = field(ui, key, "End Skew", s.skew_end, 3) {
            ed.set_spline_extra(k, id, s.skew_start, v, mode);
        }
        ui.end_row();
    });
    let mut mirror = s.mirror;
    ui.horizontal(|ui| {
        if check(ui, &mut mirror, "Mirror").changed() {
            ed.classic_set_mirror(k, id, mirror);
        }
        ui.label("Align Terrain");
        let names = ["No", "Yes, both THs", "only start TH", "only end TH", "no THs"];
        // (OMSI's names say which tile-hole ends stay open; openMapper's numbers are the file's)
        let mut m = mode;
        egui::ComboBox::from_id_salt("classic align terrain").selected_text(names[(m as usize).min(4)]).width(110.0).show_ui(ui, |ui| {
            for (i, n) in names.iter().enumerate() {
                ui.selectable_value(&mut m, i as u8, *n);
            }
        });
        if m != mode {
            ed.set_spline_extra(k, id, s.skew_start, s.skew_end, m);
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui.button("Split!").on_hover_text(tr("Cut in the middle", "Разрезать посередине")).clicked() {
            ed.classic_split();
        }
        for (pick, name) in [(Pick::NewParent, "Set New Parent..."), (Pick::AlignTo(false), "Align Start to Obj."), (Pick::AlignTo(true), "Align End to Obj.")] {
            if ui.add(egui::Button::new(name).selected(ed.classic.pick == Some(pick))).on_hover_text(pick.hint()).clicked() {
                ed.classic_arm(pick);
            }
        }
    });
    ui.horizontal(|ui| {
        if ui.add(egui::Button::new("Complete to...").selected(ed.classic.pick == Some(Pick::CompleteTo))).on_hover_text(Pick::CompleteTo.hint()).clicked() {
            ed.classic_arm(Pick::CompleteTo);
        }
        ui.label("with max. Radius");
        if let Some(v) = typed(ui, Id::new("classic max radius"), ed.classic.options.max_radius, 1) {
            ed.classic.options.max_radius = v.max(1.0);
        }
    });
    ui.horizontal_wrapped(|ui| {
        let text = |on: i64| if on == 0 { "-".to_string() } else { on.to_string() };
        ui.label(RichText::new(format!("ID {id} · {} {} · {} {}", tr("from", "от"), text(s.prev_id), tr("to", "до"), text(s.next_id))).small().color(pal().text_dim));
        if ui.button(tr("Delete", "Удалить")).clicked() {
            ed.delete_selected();
        }
    });
}

// ---------------------------------------------------------------------- Tile, Terrain

fn tile_tab(ui: &mut egui::Ui, st: &mut UiState, ed: &mut Editor, actions: &mut Vec<Action>) {
    let (k, nr) = current_tile(ed);
    let there = ed.doc.as_ref().is_some_and(|d| d.tiles.contains_key(&k));
    ui.label(RichText::new(format!("{} {} ({}, {})", "Tile Nr.", nr.map(|n| n.to_string()).unwrap_or_else(|| "-".into()), k.0, k.1)).strong());
    ui.label(RichText::new(tr("The tile in the middle of the view", "Тайл в середине вида")).small().color(pal().text_dim));
    let wide = |ui: &mut egui::Ui, on: bool, text: &str| ui.add_enabled(on, egui::Button::new(text).min_size(Vec2::new(ui.available_width(), 24.0))).clicked();
    if wide(ui, !there, "Create New Tile Here") {
        if let Err(e) = ed.add_tile_at(ed.classic.centre) {
            ed.toast(e);
        }
    }
    // (a tile with things on it is asked about; undo brings it back either way)
    let asked: bool = ui.data(|d| d.get_temp(Id::new(("classic delete tile", k)))).unwrap_or(false);
    let holds = ed.doc.as_ref().and_then(|d| d.tiles.get(&k)).map(|t| t.tile.objects.len() + t.tile.splines.len()).unwrap_or(0);
    let mut ask = asked && there;
    if ask {
        ui.label(RichText::new(format!("{} {holds}", tr("Objects and splines on it:", "Объектов и сплайнов на нём:"))).color(pal().warn));
        ui.horizontal(|ui| {
            if ui.button(tr("Delete it", "Удалить")).clicked() {
                ed.remove_tile_key(k);
                ask = false;
            }
            if ui.button(tr("Keep it", "Оставить")).clicked() {
                ask = false;
            }
        });
    } else if wide(ui, there, "Delete this Tile") {
        if holds == 0 {
            ed.remove_tile_key(k);
        } else {
            ask = true;
        }
    }
    ui.data_mut(|d| d.insert_temp(Id::new(("classic delete tile", k)), ask));
    ui.add_space(6.0);
    let water = ed.doc.as_ref().and_then(|d| d.tiles.get(&k)).and_then(|t| t.water);
    let lowest = ed.doc.as_ref().and_then(|d| d.tiles.get(&k)).map(|t| t.terrain.heights.iter().copied().fold(f32::MAX, f32::min)).unwrap_or(0.0);
    ui.horizontal(|ui| {
        if ui.add_enabled(there && water.is_none(), egui::Button::new("Add Water")).clicked() {
            ed.set_water(k, Some(lowest + 1.0));
        }
        if ui.add_enabled(water.is_some(), egui::Button::new("Remove Water")).clicked() {
            ed.set_water(k, None);
        }
    });
    ui.add_space(6.0);
    if wide(ui, true, "Aerial Download, DEM...") {
        actions.push(Action::Geo);
    }
    if wide(ui, there, "Convert into x terrain...") {
        actions.push(Action::ExportTiles);
    }
    roadmap_button(ui, st, ed, actions);
    // openMapper's own, for the same tile
    ed.picked_tile = there.then_some(k);
    ui.separator();
    ui.label(RichText::new(tr("More (openMapper)", "Ещё (openMapper)")).color(pal().text_dim));
    if ui.button(tr("A ring of tiles round the map", "Кольцо тайлов вокруг карты")).clicked() {
        let added = ed.grow_map();
        ed.toast(format!("{} {added}", tr("Tiles added:", "Тайлов добавлено:")));
    }
    water_panel(ui, ed);
    crate::ui_geo::tiles_panel(ui, &mut st.geo);
    ed.end_panel_step_if_idle(ui.ctx());
}

/// OMSI's "Create Roadmap". One that is there is asked about: it may have been worked on by hand.
fn roadmap_button(ui: &mut egui::Ui, st: &UiState, ed: &Editor, actions: &mut Vec<Action>) {
    let Some(dir) = ed.doc.as_ref().map(|d| d.dir.clone()) else { return };
    if let Some(job) = &st.roadmap {
        ui.add(egui::ProgressBar::new(job.percent() as f32 / 100.0).text(format!("Create Roadmap  {} %", job.percent())));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        return;
    }
    let id = Id::new("classic roadmap again");
    let mut ask = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if ask {
        ui.label(RichText::new(tr("This map has a roadmap already.", "У этой карты уже есть обзорная карта.")).color(pal().warn));
        ui.horizontal(|ui| {
            if ui.button(tr("Replace it", "Заменить")).clicked() {
                actions.push(Action::CreateRoadmap);
                ask = false;
            }
            if ui.button(tr("Keep it", "Оставить")).clicked() {
                ask = false;
            }
        });
    } else {
        let button = ui.add_enabled(crate::roadmap::AVAILABLE, egui::Button::new("Create Roadmap").min_size(Vec2::new(ui.available_width(), 24.0)));
        let button = button.on_disabled_hover_text(tr("Only on Windows: it is drawn as OMSI's editor draws it", "Только в Windows: рисуется так же, как в редакторе OMSI"));
        if button.clicked() {
            ask = crate::roadmap_job::there(&dir);
            if !ask {
                actions.push(Action::CreateRoadmap);
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(id, ask));
}

fn terrain_tab(ui: &mut egui::Ui, st: &mut UiState, ed: &mut Editor, swatches: &HashMap<String, egui::TextureHandle>, wanted: &mut Vec<String>, actions: &mut Vec<Action>) {
    if !matches!(ed.tool, Tool::Terrain | Tool::Paint) {
        ed.set_tool(Tool::Terrain);
    }
    // OMSI 2's buttons first; what else there is follows below them
    let shaping = ed.tool == Tool::Terrain;
    ui.horizontal_wrapped(|ui| {
        for (m, name) in [
            (TerrainMode::Raise, "Higher"),
            (TerrainMode::Lower, "Lower"),
            (TerrainMode::Flatten, "Set Height to"),
            (TerrainMode::ToSurface, "Align to objects or splines"),
            (TerrainMode::Water, "Water"),
        ] {
            if ui.add(egui::Button::new(name).selected(shaping && ed.terrain_mode == m)).clicked() {
                ed.set_tool(Tool::Terrain);
                ed.terrain_mode = m;
            }
        }
        for (rub, name) in [(false, "Paint on Layer"), (true, "Rubber on Layer")] {
            if ui.add(egui::Button::new(name).selected(!shaping && ed.paint_erase == rub)).clicked() {
                ed.set_tool(Tool::Paint);
                ed.paint_erase = rub;
            }
        }
    });
    ui.separator();
    if ed.tool == Tool::Paint {
        ui.spacing_mut().slider_width = (ui.available_width() - 150.0).clamp(50.0, 200.0);
        paint_panel(ui, st, ed, swatches, wanted, actions);
    } else {
        terrain_panel(ui, st, ed, actions);
    }
}

// ---------------------------------------------------------------------- the rest

fn trips_tab(ui: &mut egui::Ui, st: &mut UiState, p: &mut ClassicPanel, ed: &mut Editor, actions: &mut Vec<Action>) {
    if ui.add(egui::Button::new("Edit Timetable...").min_size(Vec2::new(ui.available_width(), 26.0))).clicked() {
        actions.push(Action::OpenLines);
    }
    if ui.add(egui::Button::new("Find Errors").min_size(Vec2::new(ui.available_width(), 24.0))).clicked() {
        st.check.open = true;
        st.check.issues = None;
    }
    check(ui, &mut ed.show_lanes, tr("Show the paths", "Показать пути"));
    let Some(doc) = ed.doc.as_ref() else { return };
    let tt = &doc.timetable;
    ui.add_space(4.0);
    ui.label(RichText::new(format!("{} ({})", "Trips", tt.trips.len())).strong());
    ui.label(RichText::new(tr("Click one to edit its stops and its track here", "Щёлкните рейс, чтобы изменить здесь его остановки и путь")).small().color(pal().text_dim));
    ui.add(egui::TextEdit::singleline(&mut p.trip_filter).hint_text(tr("Filter", "Фильтр")).desired_width(f32::INFINITY));
    let f = p.trip_filter.trim().to_lowercase();
    let rows: Vec<(String, String)> = tt.trips.iter().map(|t| (format!("{}{}{}", t.name, if t.line.is_empty() { String::new() } else { format!(" · {}", t.line) }, if t.terminus.is_empty() { String::new() } else { format!(" · {}", t.terminus) }), t.name.clone())).filter(|r| f.is_empty() || r.0.to_lowercase().contains(&f)).collect();
    if ui.add(egui::Button::new("New Trip").min_size(Vec2::new(ui.available_width(), 24.0))).on_hover_text(tr("Then click its stops in the view, in the order the bus calls at them: the track between them is found by itself", "Затем щёлкайте остановки в виде по порядку: путь между ними находится сам")).clicked() {
        actions.push(Action::ClassicNewTrip(false));
    }
    listed(ui, "classic trips", rows.len(), 300.0, |ui, i| {
        if ui.add(egui::Button::selectable(false, &rows[i].0).truncate()).clicked() {
            actions.push(Action::ClassicTrip(rows[i].1.clone()));
        }
    });
    ui.add_space(4.0);
    ui.label(RichText::new(format!("{} ({})", "Tracks", tt.tracks.len())).strong());
    ui.label(RichText::new(tr("A track belongs to the trip of the same name", "Путь принадлежит рейсу с тем же именем")).small().color(pal().text_dim));
    if ui.add(egui::Button::new("New Track").min_size(Vec2::new(ui.available_width(), 24.0))).on_hover_text(tr("Then click its paths in the view, one after the other, and add the stops afterwards. It makes a trip of the same name with it", "Затем щёлкайте его пути в виде один за другим, остановки добавьте после. Вместе с ним создаётся рейс с тем же именем")).clicked() {
        actions.push(Action::ClassicNewTrip(true));
    }
    let names: Vec<(String, String)> = tt.tracks.iter().map(|t| (crate::timetable::track_name(t), t.entries.len())).map(|(n, k)| (format!("{n} · {k}"), n)).filter(|n| f.is_empty() || n.0.to_lowercase().contains(&f)).collect();
    listed(ui, "classic tracks", names.len(), 200.0, |ui, i| {
        let (text, name) = &names[i];
        if ui.add_enabled(tt.trip(name).is_some(), egui::Button::selectable(false, text).truncate()).clicked() {
            actions.push(Action::ClassicTrip(name.clone()));
        }
    });
}

/// A framed list that scrolls, only the rows in sight drawn.
pub(super) fn listed(ui: &mut egui::Ui, id: &str, n: usize, height: f32, mut row: impl FnMut(&mut egui::Ui, usize)) {
    Frame::new().fill(pal().field).stroke(Stroke::new(1.0, pal().border)).inner_margin(Margin::same(3)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let h = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical().id_salt(id).max_height(height).auto_shrink([false, true]).show_rows(ui, h, n.max(1), |ui, range| {
            for i in range {
                if i < n {
                    row(ui, i);
                } else {
                    ui.label(RichText::new(tr("(none)", "(нет)")).color(pal().text_dim));
                }
            }
        });
    });
}

fn export_tab(ui: &mut egui::Ui, ed: &mut Editor, actions: &mut Vec<Action>) {
    ui.add(egui::Label::new(RichText::new(tr("Click splines in the view to put them on the list, again to take them off.", "Щёлкайте сплайны в виде, чтобы добавить их в список; ещё раз: убрать.")).small().color(pal().text_dim)).wrap());
    let doc = ed.doc.as_ref();
    // (one deleted since is not exported)
    let gone: Vec<(TileKey, i64)> = ed.classic.export.iter().filter(|(k, id)| doc.and_then(|d| d.spline(*k, *id)).is_none()).copied().collect();
    ed.classic.export.retain(|e| !gone.contains(e));
    ui.horizontal(|ui| {
        if ui.button("Clear!").clicked() {
            ed.classic.export.clear();
            ed.classic_show_export();
        }
        if ui.add_enabled(!ed.classic.export.is_empty(), egui::Button::new("Export...")).on_hover_text(tr("A text file with the splines as a tile file (.map) has them", "Текстовый файл со сплайнами в том виде, как в файле тайла (.map)")).clicked() {
            actions.push(Action::ClassicExport);
        }
    });
    let rows: Vec<(String, (TileKey, i64))> = ed.classic.export.iter().filter_map(|(k, id)| ed.doc.as_ref()?.spline(*k, *id).map(|s| (format!("{} ({id}) {:.1} m", s.file.rsplit('\\').next().unwrap_or(&s.file), s.length), (*k, *id)))).collect();
    ui.label(format!("{}: {}", "Splines", rows.len()));
    listed(ui, "classic export", rows.len(), 500.0, |ui, i| {
        if ui.add(egui::Button::selectable(false, &rows[i].0).truncate()).clicked() {
            let (k, id) = rows[i].1;
            if let Some(s) = ed.doc.as_ref().and_then(|d| d.spline(k, id)) {
                actions.push(Action::LookAt(tile_origin(k) + glam::DVec2::new(s.pos[0], s.pos[1])));
            }
        }
    });
}

fn signals_tab(ui: &mut egui::Ui, ed: &mut Editor, lib: &Library, actions: &mut Vec<Action>) {
    let Some(doc) = ed.doc.as_ref() else { return };
    let routes = doc.traffic.signal_routes.clone();
    ui.label(RichText::new(format!("{} ({})", tr("Signal routes", "Маршруты сигналов"), routes.len())).strong());
    ui.label(RichText::new(tr("Click one to edit it: its track pieces, distant and next signal, signal state and speed limit", "Щёлкните маршрут, чтобы изменить его участки, предсигнал, следующий сигнал, показание и скорость")).small().color(pal().text_dim));
    // (names are read off the whole map: only for the rows in sight)
    listed(ui, "classic signals", routes.len(), 460.0, |ui, i| {
        let r = &routes[i];
        let text = format!("{i}: {} · {} {}{}", crate::ui_signals::name_of(ed, lib, r.signal.0), r.entries.len(), tr("pieces", "участков"), r.speed_limit.map(|v| format!(" · {v:.0} km/h")).unwrap_or_default());
        if ui.add(egui::Button::selectable(false, text).truncate()).clicked() {
            actions.push(Action::ClassicSignalRoute(Some(i)));
        }
    });
    if ui.button("Add Route").on_hover_text(tr("Opens the window with the routes: select a signal in the view, then New route there", "Открывает окно маршрутов: выберите сигнал в виде и нажмите там «Новый маршрут»")).clicked() {
        actions.push(Action::ClassicSignalRoute(None));
    }
}

fn priority_tab(ui: &mut egui::Ui, ed: &mut Editor) {
    ui.add(egui::Label::new(RichText::new(tr("Objects of priority 0 are always drawn; those of 1 and 2 only from that object complexity in the game's options on.", "Объекты приоритета 0 видны всегда, 1 и 2 только при соответствующей сложности объектов в настройках игры.")).small().color(pal().text_dim)).wrap());
    ui.add_space(4.0);
    ui.label(RichText::new("Set Priority").strong());
    for (p, name) in [(0u8, tr("0 = Minimal", "0 = минимум")), (1, tr("1 = Standard (yellow)", "1 = обычный (жёлтый)")), (2, tr("2 = Full (red)", "2 = полный (красный)"))] {
        if radio(ui, ed.classic.priority == p, name).clicked() {
            ed.classic.priority = p;
        }
    }
    ui.add_space(4.0);
    ui.label(RichText::new(tr("A click", "Щелчок")).strong());
    for (by, name) in [(Priority::Select, tr("only selects", "только выбирает")), (Priority::Direct, tr("Selection direct: sets it", "напрямую: задаёт объекту")), (Priority::Circle, tr("via Circle: sets all inside", "кругом: задаёт всем внутри"))] {
        if radio(ui, ed.classic.priority_by == by, name).clicked() {
            ed.classic.priority_by = by;
        }
    }
    ui.horizontal(|ui| {
        ui.label("Circle Radius");
        if let Some(v) = typed(ui, Id::new("classic circle"), ed.classic.priority_radius, 1) {
            ed.classic.priority_radius = v.clamp(0.5, 500.0);
        }
    });
    let ids: Vec<(TileKey, i64)> = ed.selection().into_iter().filter_map(|s| match s {
        Sel::Object(k, id) | Sel::Attached(k, id) => Some((k, id)),
        Sel::Spline(..) => None,
    }).collect();
    if !ids.is_empty() {
        ui.separator();
        let mut have: Vec<u8> = ids.iter().filter_map(|(_, id)| ed.doc.as_ref().map(|d| crate::detail::of(d, *id))).collect();
        have.sort();
        have.dedup();
        let have: Vec<String> = have.iter().map(|p| p.to_string()).collect();
        ui.label(format!("{} {} · {} {}", tr("Selected:", "Выбрано:"), ids.len(), tr("priority", "приоритет"), have.join(", ")));
        if ui.button(format!("{} {}", tr("Give them priority", "Задать им приоритет"), ed.classic.priority)).clicked() {
            ed.classic_set_priority(&ids);
        }
    }
}

fn chrono_tab(ui: &mut egui::Ui, p: &mut ClassicPanel, ed: &mut Editor, actions: &mut Vec<Action>) {
    let Some(doc) = ed.doc.as_ref() else { return };
    let root = doc.chrono_root();
    if p.chrono.as_ref().is_none_or(|c| c.0 != root) {
        p.chrono = Some((root.clone(), crate::ui_chrono::events(&root)));
    }
    let day = |d: i32| if d == 0 { "…".to_string() } else { format!("{:02}.{:02}.{}", d % 100, d / 100 % 100, d / 10_000) };
    ui.label(RichText::new("Work on Chrono Event:").strong());
    let list = p.chrono.as_ref().map(|c| c.1.clone()).unwrap_or_default();
    listed(ui, "classic chrono", list.len(), 380.0, |ui, i| {
        let (name, from, to) = &list[i];
        if ui.add(egui::Button::selectable(false, format!("{name} · {} - {}", day(*from), day(*to))).truncate()).clicked() {
            actions.push(Action::Chrono);
        }
    });
    if ui.add(egui::Button::new(tr("Edit the events...", "Правка событий...")).min_size(Vec2::new(ui.available_width(), 26.0))).clicked() {
        actions.push(Action::Chrono);
    }
    ui.add(egui::Label::new(RichText::new(tr("There an event is worked on: what is changed on the map then belongs to it (Chrono +), objects are taken off from its day on (Chrono -), and the map is shown as on any day.", "Там идёт работа над событием: изменения карты относятся к нему (Chrono +), объекты снимаются с его дня (Chrono -), а карта показывается на любой день.")).small().color(pal().text_dim)).wrap());
    if small_button(ui, Icon::Refresh, tr("Read the list again", "Перечитать список")) {
        p.chrono = None;
    }
}

// ---------------------------------------------------------------------- menus

/// OMSI 2's own menus, for the mode; openMapper's follow them in one of their own.
pub(super) fn classic_menus(ui: &mut egui::Ui, st: &mut UiState, ed: &mut Editor, prefs: &Prefs, actions: &mut Vec<Action>) {
    use crate::controls::{key_text as key, Cmd};
    ui.menu_button("Map", |ui| {
        if menu_item(ui, Icon::Open, "Change...", "", true) {
            actions.push(Action::OpenDialog);
        }
        if menu_item(ui, Icon::Save, "Save", &key(Cmd::Save), true) {
            actions.push(Action::Save);
        }
        if menu_item(ui, Icon::Tune, "General Properties...", "", true) {
            actions.push(Action::MapSettings);
        }
        if menu_item(ui, Icon::Refresh, "Refresh", "", ed.doc.as_ref().is_some_and(|d| !d.fresh)) {
            actions.push(Action::ReloadFromDisk);
        }
        if menu_item(ui, Icon::Visible, "Set View as Default", "", true) {
            actions.push(Action::SetMapCamera);
        }
        ui.menu_button("Go to entrypoint...", |ui| {
            let points: Vec<(String, i64)> = ed.doc.as_ref().map(|d| d.global.entry_points.iter().map(|e| (e.name.clone(), e.object_id)).collect()).unwrap_or_default();
            if points.is_empty() {
                ui.label(RichText::new(tr("(none)", "(нет)")).color(pal().text_dim));
            }
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for (name, id) in points {
                    if ui.button(name).clicked() {
                        let at = ed.doc.as_ref().and_then(|d| d.tiles.iter().find_map(|(k, t)| t.tile.objects.iter().find(|o| o.id == id).map(|o| tile_origin(*k) + glam::DVec2::new(o.pos[0], o.pos[1]))));
                        match at {
                            Some(p) => actions.push(Action::LookAt(p)),
                            None => ed.toast(tr("Its object is not on the map", "Её объекта нет на карте")),
                        }
                        ui.close();
                    }
                }
            });
        });
        ui.separator();
        if menu_item(ui, Icon::Logout, "Quit", "", true) {
            actions.push(Action::Quit);
        }
    });
    ui.menu_button("AI Traffic", |ui| {
        if menu_item(ui, Icon::Car, "List...", &key(Cmd::Traffic), true) {
            actions.push(Action::OpenTraffic);
        }
    });
    ui.menu_button("Helpers", |ui| {
        check(ui, &mut ed.show_technical, "Show Helpers");
        check(ui, &mut ed.show_lanes, "Spline Paths");
        check(ui, &mut ed.show_grid, "Grid");
        check(ui, &mut ed.show_names, tr("Names", "Названия"));
        ui.separator();
        // (what is in the way of a click can be put out of sight)
        for (i, name) in [tr("Hide trees", "Скрыть деревья"), tr("Hide other objects", "Скрыть другие объекты"), tr("Hide splines", "Скрыть сплайны")].into_iter().enumerate() {
            check(ui, &mut ed.hide[i], name);
        }
    });
    ui.menu_button("Extras", |ui| {
        if menu_item(ui, Icon::Settings, "Options...", &key(Cmd::Settings), true) {
            st.help_open = true;
        }
        let mut alt = ed.classic.alt_view;
        if check(ui, &mut alt, "Alt. View Control").on_hover_text(tr("The right button turns the view, Shift with it zooms: no need to press the wheel", "Правая кнопка вращает вид, с Shift приближает: колесо нажимать не нужно")).changed() {
            actions.push(Action::SetClassicAltView(alt));
        }
        super::edit_in_omsi_switch(ui, prefs, actions);
        if menu_item(ui, Icon::Keyboard, tr("Controls", "Управление"), "", true) {
            st.help_open = true;
            st.settings_tab = 3;
        }
        ui.separator();
        let mut on = prefs.omsi_classic;
        if check(ui, &mut on, "OMSI classic").on_hover_text(tr("Off: openMapper's own layout", "Выключено: собственный вид openMapper")).changed() {
            actions.push(Action::SetClassic(on));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_read_with_a_comma_or_a_point() {
        assert_eq!(parse_number(" 12,5 "), Some(12.5));
        assert_eq!(parse_number("-3.25"), Some(-3.25));
        assert_eq!(parse_number("abc"), None);
        assert_eq!(parse_number("inf"), None);
        assert_eq!(number(-0.0001, 3), "0.000");
        assert_eq!(number(-1.5, 1), "-1.5");
    }

    #[test]
    fn the_list_has_what_the_map_uses_and_what_was_loaded() {
        let mut ed = Editor::default();
        ed.classic.used.rev = Some(1);
        ed.classic.used.objects.insert("Sceneryobjects\\A\\x.sco".into());
        ed.classic.loaded_objects.insert("sceneryobjects\\a\\X.sco".into());
        ed.classic.loaded_objects.insert("Sceneryobjects\\B\\y.sco".into());
        let mut l = TypeList::default();
        l.refresh(&ed, &Library::default(), Kind::Object, "");
        assert_eq!(l.count, 2);
        assert_eq!(l.dirs.iter().map(|d| d.0.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        l.refresh(&ed, &Library::default(), Kind::Object, "Y.s");
        assert_eq!(l.count, 1);
    }
}
