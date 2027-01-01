//! A trip's stops, one under the other, put in order by dragging, and what is told of a stop
//! while a route is built: how many people wait there and get off, and the other lines that
//! call. Makers put several stop objects on one spot, one per group of lines; by these labels
//! they are told apart, in the list and beside the stops in the view.

use egui::{CornerRadius, Sense};

use super::*;

/// The stop being dragged: its place in the list.
struct Dragged(usize);

/// The labels are hidden when the eye is farther off than this (m); the trip's own stops keep
/// theirs a little longer.
const LABELS_FROM: f64 = 450.0;

/// How often the lines at the stops are read again (s).
const LINES_EVERY: f32 = 1.0;

/// The most labels drawn at once.
const MOST: usize = 60;

/// Stops nearer than this (m) that point the same way (within so many degrees) are on one spot.
const SPOT: f64 = 0.5;
const SPOT_TURN: f64 = 5.0;

/// What a label in the view stands for: a stop, or the others on a spot, listed when clicked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Under {
    Stop(i64),
    Spot(i64),
}

impl Under {
    pub fn id(self) -> i64 {
        match self {
            Under::Stop(id) | Under::Spot(id) => id,
        }
    }
}

/// Stops on one spot are given the same `spot`: the number of the first of them.
pub(super) fn same_spot(stops: &mut [MapStop]) {
    let mut by_x: Vec<usize> = (0..stops.len()).collect();
    by_x.sort_by(|&a, &b| stops[a].pos.x.total_cmp(&stops[b].pos.x).then(stops[a].id.cmp(&stops[b].id)));
    for s in stops.iter_mut() {
        s.spot = s.id;
    }
    for (k, &i) in by_x.iter().enumerate() {
        for &j in by_x[..k].iter().rev().take_while(|&&j| stops[i].pos.x - stops[j].pos.x < SPOT) {
            let turn = (stops[i].heading - stops[j].heading).rem_euclid(360.0);
            if stops[i].pos.distance(stops[j].pos) < SPOT && turn.min(360.0 - turn) < SPOT_TURN {
                stops[i].spot = stops[j].spot;
                break;
            }
        }
    }
}

/// The stop whose mark lies nearest to the line of sight, within reach of a click.
pub(super) fn mark_under(stops: &[MapStop], (o, d): (DVec3, DVec3)) -> Option<i64> {
    let d = d.normalize_or_zero();
    let off = |p: DVec3| {
        let v = p - o;
        (v - d * v.dot(d).max(0.0)).length()
    };
    stops.iter().map(|s| (s.id, off(s.pos))).filter(|x| x.1 < super::PICK_REACH).min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0))).map(|x| x.0)
}

/// The stops of a spot, those of the trip's own line first, and how many these are. `calls`:
/// where the trip itself calls already, `lines`: the lines at each stop.
fn own_first(spot: &[i64], own: &str, calls: &[i64], lines: &HashMap<i64, Vec<String>>) -> (Vec<i64>, usize) {
    let own = own.trim();
    let rank = |id: &i64| match () {
        _ if calls.contains(id) => 0,
        _ if !own.is_empty() && lines.get(id).is_some_and(|l| l.iter().any(|x| x.eq_ignore_ascii_case(own))) => 1,
        _ => 2,
    };
    let mut v = spot.to_vec();
    v.sort_by_key(|id| (rank(id), *id));
    let n = v.iter().filter(|id| rank(id) < 2).count();
    (v, n)
}

/// The one stop of a spot a click on the stop itself picks: the only one there, the only one
/// the trip calls at, else the only one its line does.
fn one_of(spot: &[i64], own: &str, calls: &[i64], lines: &HashMap<i64, Vec<String>>) -> Option<i64> {
    if let [one] = spot {
        return Some(*one);
    }
    let (v, n) = own_first(spot, own, calls, lines);
    let here = v.iter().filter(|id| calls.contains(id)).count();
    (here == 1 || (here == 0 && n == 1)).then(|| v[0])
}

/// What the stops of a trip become: the new list, and for each the place it had before (None:
/// put in).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Order {
    pub stations: Vec<i64>,
    pub from: Vec<Option<usize>>,
}

impl Order {
    pub fn of(stations: &[i64]) -> Order {
        Order { stations: stations.to_vec(), from: (0..stations.len()).map(Some).collect() }
    }

    pub fn remove(&mut self, i: usize) {
        self.stations.remove(i);
        self.from.remove(i);
    }

    pub fn push(&mut self, id: i64) {
        self.stations.push(id);
        self.from.push(None);
    }

    /// The stop at `i` goes into the gap before the stop at `gap` (the length: the end).
    /// False: it lies there already.
    pub fn drag(&mut self, i: usize, gap: usize) -> bool {
        if i >= self.stations.len() || gap > self.stations.len() || gap == i || gap == i + 1 {
            return false;
        }
        let to = if gap > i { gap - 1 } else { gap };
        let (id, f) = (self.stations.remove(i), self.from.remove(i));
        self.stations.insert(to, id);
        self.from.insert(to, f);
        true
    }

    /// Where the stop that was at `i` is now.
    pub fn now(&self, i: usize) -> Option<usize> {
        self.from.iter().position(|f| *f == Some(i))
    }
}

/// People at a stop as its label says it.
pub(super) fn people(p: &crate::stops::StopSettings) -> String {
    let on = match (p.enter_min.min(p.enter_max), p.enter_max) {
        (_, max) if max <= 0 => String::new(),
        (min, max) if min == max => format!("{} {max}", tr("waiting", "ждут")),
        (min, max) => format!("{} {min}–{max}", tr("waiting", "ждут")),
    };
    let off = if p.exit > 0 { format!("{} {}", tr("getting off", "выходят"), p.exit) } else { String::new() };
    match (on.is_empty(), off.is_empty()) {
        (true, true) => tr("nobody gets on or off", "никто не садится и не выходит").into(),
        (true, false) => format!("{off} · {}", tr("alighting only", "только высадка")),
        (false, true) => format!("{on} · {}", tr("boarding only", "только посадка")),
        (false, false) => format!("{on} · {off}"),
    }
}

/// The lines calling at each stop, in order.
pub(super) fn lines_at(tt: &Timetable) -> HashMap<i64, Vec<String>> {
    let mut out: HashMap<i64, Vec<String>> = HashMap::new();
    for t in &tt.trips {
        let line = t.line.trim();
        if line.is_empty() {
            continue;
        }
        for id in &t.stations {
            let v = out.entry(*id).or_default();
            if !v.iter().any(|x| x.eq_ignore_ascii_case(line)) {
                v.push(line.to_string());
            }
        }
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| natural(a).cmp(&natural(b)));
    }
    out
}

/// A line's number for sorting: 2 before 10, N2 beside N10.
fn natural(s: &str) -> (String, u64, String) {
    let s = s.to_uppercase();
    let a: String = s.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let n: String = s[a.len()..].chars().take_while(|c| c.is_ascii_digit()).collect();
    let rest = s[a.len() + n.len()..].to_string();
    (a, n.parse().unwrap_or(0), rest)
}

impl TimetableUi {
    /// The two labels, on or off.
    pub(super) fn label_switches(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Show at the stops", "Показывать у остановок")).small().color(pal().text_dim));
            ui.checkbox(&mut self.show_people, tr("Passengers", "Пассажиры")).on_hover_text(tr("How many wait at each stop and get off there, in the list and on the map", "Сколько людей ждёт на остановке и выходит, в списке и на карте"));
            ui.checkbox(&mut self.show_lines, tr("Other routes", "Другие линии")).on_hover_text(tr("Which other lines call at each stop, in the list and on the map", "Какие ещё линии останавливаются здесь, в списке и на карте"));
        });
    }

    /// The lines at the stops read again, now and then.
    pub(super) fn read_lines(&mut self, tt: &Timetable) {
        if self.lines_read.is_some_and(|t| t.elapsed().as_secs_f32() < LINES_EVERY) {
            return;
        }
        self.lines_at = lines_at(tt);
        self.lines_read = Some(std::time::Instant::now());
    }

    /// The other lines at a stop, the trip's own left out.
    fn others_at(&self, id: i64, own: &str) -> String {
        let v: Vec<&str> = self.lines_at.get(&id).into_iter().flatten().map(|s| s.as_str()).filter(|s| !s.eq_ignore_ascii_case(own.trim())).collect();
        if v.is_empty() { tr("no other routes", "других линий нет").into() } else { v.join(", ") }
    }

    /// What is told of a stop, a line each: what is switched on.
    pub(super) fn told(&self, s: &MapStop, own: &str) -> Vec<String> {
        let (people, lines) = (self.show_people.then(|| people(&s.people)), self.show_lines.then(|| self.others_at(s.id, own)));
        people.into_iter().chain(lines).collect()
    }

    /// All there is to tell of a stop, a line each.
    pub(super) fn told_whole(&self, s: &MapStop, own: &str) -> Vec<String> {
        vec![people(&s.people), self.others_at(s.id, own)]
    }

    /// The trip's stops: dragged into order, taken out, shown on the map. The list as it is
    /// after this frame's edit, if there was one.
    pub(super) fn stop_rows(&mut self, ui: &mut egui::Ui, doc: &mut Document, name: &str, actions: &mut Vec<Action>) -> Option<Order> {
        let Some((stations, own)) = doc.timetable.trip(name).map(|t| (t.stations.clone(), t.line.clone())) else { return None };
        self.read_lines(&doc.timetable);
        let n = stations.len();
        // (one put at the end is scrolled into sight)
        let last = stations.last().copied();
        let grown = self.listed.as_ref().is_some_and(|(t, m, l)| t == name && n > *m && *l != last);
        self.listed = Some((name.to_string(), n, last));
        let mut order = Order::of(&stations);
        let mut take = None;
        let mut rows: Vec<egui::Rect> = Vec::new();
        let dragged = egui::DragAndDrop::payload::<Dragged>(ui.ctx()).map(|d| d.0);
        for (i, &id) in stations.iter().enumerate() {
            let stop = self.stops.iter().find(|s| s.id == id).cloned();
            let row = ui.scope(|ui| {
                if dragged == Some(i) {
                    ui.set_opacity(0.45);
                }
                ui.horizontal(|ui| {
                    let grip = grip(ui).on_hover_text(tr("Drag to put the stop elsewhere in the order", "Перетащите, чтобы поменять порядок"));
                    let dot = if i == 0 { pal().ok } else if i + 1 == n { pal().error } else { pal().text };
                    ui.label(RichText::new(format!("{:>2}.", i + 1)).color(dot).monospace());
                    let mut text = self.stop_name(&doc.timetable, id);
                    if stop.is_none() {
                        text = format!("{text} ({})", tr("not on the map", "нет на карте"));
                    }
                    let about = std::iter::once(format!("ID {id}")).chain(stop.iter().flat_map(|s| self.told_whole(s, &own))).collect::<Vec<_>>().join("\n");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if small_button(ui, Icon::Delete, tr("Take out", "Убрать")) {
                            take = Some(i);
                        }
                        if let Some(s) = &stop {
                            if small_button(ui, Icon::Focus, tr("Show on the map", "Показать на карте")) {
                                actions.push(Action::LookAt(s.pos.truncate()));
                            }
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let c = if stop.is_some() { pal().text_strong } else { pal().warn };
                            let r = ui.add(egui::Label::new(RichText::new(text).color(c)).truncate().selectable(false).sense(Sense::click_and_drag())).on_hover_text(about).on_hover_cursor(egui::CursorIcon::Grab);
                            if grip.drag_started() || r.drag_started() {
                                egui::DragAndDrop::set_payload(ui.ctx(), Dragged(i));
                            }
                        });
                    });
                });
                if let Some(s) = &stop {
                    for t in self.told(s, &own) {
                        ui.horizontal(|ui| {
                            ui.add_space(48.0);
                            ui.add(egui::Label::new(RichText::new(t).small().color(pal().text_dim)).wrap());
                        });
                    }
                }
            });
            if grown && i + 1 == n {
                row.response.scroll_to_me(None);
            }
            rows.push(row.response.rect);
            if i + 1 < n {
                self.via_rows(ui, doc, name, i, actions);
            }
        }
        let mut changed = false;
        if let (Some(i), Some(at)) = (dragged, ui.ctx().pointer_latest_pos()) {
            let gap = gap_at(&rows, at.y);
            let inside = ui.clip_rect().x_range().contains(at.x);
            if inside && gap != i && gap != i + 1 {
                let y = if gap < rows.len() { rows[gap].top() - 1.0 } else { rows.last().map(|r| r.bottom() + 1.0).unwrap_or(at.y) };
                ui.painter().hline(ui.max_rect().x_range(), y, egui::Stroke::new(2.0, pal().accent));
            }
            // (at the list's edge it scrolls on)
            let c = ui.clip_rect();
            let push = if at.y < c.top() + 24.0 { 6.0 } else if at.y > c.bottom() - 24.0 { -6.0 } else { 0.0 };
            if push != 0.0 {
                ui.scroll_with_delta(Vec2::new(0.0, push));
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            ui.ctx().request_repaint();
            if ui.input(|x| x.pointer.any_released()) {
                egui::DragAndDrop::clear_payload(ui.ctx());
                changed = inside && order.drag(i, gap);
            }
        }
        if let Some(i) = take.filter(|_| !changed) {
            doc.timetable.vias_without_stop(name, i);
            order.remove(i);
            changed = true;
        }
        if n == 0 {
            ui.label(RichText::new(tr("No stops yet: Pick stops on the map, or Add stop… above.", "Остановок пока нет: «Выбрать на карте» или «Добавить…» выше.")).color(pal().text_dim));
        }
        changed.then_some(order)
    }

    /// The label under the pointer: its stop (a click there picks it, where several stops lie
    /// on one spot), or the spot whose other stops it lists.
    pub(super) fn label_under(&self, at: egui::Pos2) -> Option<Under> {
        self.label_rects.iter().rev().find(|(r, _)| r.contains(at)).map(|x| x.1)
    }

    /// The stop a click on stop `id` itself picks for `trip`; Err: several stand there and
    /// which is meant cannot be told (the spot).
    pub(super) fn own_of_spot(&self, tt: &Timetable, trip: &str, id: i64) -> Result<i64, i64> {
        let (Some(s), Some(t)) = (self.stops.iter().find(|s| s.id == id), tt.trip(trip)) else { return Ok(id) };
        let spot: Vec<i64> = self.stops.iter().filter(|x| x.spot == s.spot).map(|x| x.id).collect();
        one_of(&spot, &t.line, &t.stations, &lines_at(tt)).ok_or(s.spot)
    }

    /// The labels beside the stops in the view: those that can be picked, else the trip's own.
    /// Where several stops stand on one spot the line's own is on top, the others are folded
    /// into a row below it.
    pub fn paint_labels(&mut self, ctx: &egui::Context, ed: &Editor, cam: &crate::camera::Camera, view: egui::Rect) {
        self.label_rects.clear();
        // (to be picked they need their names, whatever is told of them)
        let quiet = !self.show_people && !self.show_lines && !self.picking;
        if (!self.open && !self.beside(ed)) || (quiet && self.spot_open.is_none()) {
            return;
        }
        let Some(trip) = ed.doc.as_ref().and_then(|d| d.timetable.trip(self.trip.as_deref()?)) else { return };
        let own = trip.line.trim().to_string();
        let stations = trip.stations.clone();
        let mut spots: HashMap<i64, Vec<&MapStop>> = HashMap::new();
        for s in &self.stops {
            let k = stations.contains(&s.id);
            if self.picking && cam.distance < LABELS_FROM || k && cam.distance < LABELS_FROM * 2.0 {
                spots.entry(s.spot).or_default().push(s);
            }
        }
        // (a spot counts as one label, however many stops it has)
        let mut show: Vec<(egui::Pos2, i64, Vec<&MapStop>)> = spots
            .into_iter()
            .filter(|(spot, _)| !quiet || self.spot_open == Some(*spot))
            .filter_map(|(spot, v)| {
                let (x, y) = crate::selection::project(cam, v[0].pos + DVec3::Z * 0.3, view.width(), view.height())?;
                let at = view.min + Vec2::new(x, y);
                view.contains(at).then_some((at, spot, v))
            })
            .collect();
        let mid = view.center();
        show.sort_by(|a, b| a.0.distance(mid).total_cmp(&b.0.distance(mid)).then(a.1.cmp(&b.1)));
        show.truncate(MOST);
        // (the one listed whole takes its place first)
        show.sort_by(|a, b| (self.spot_open != Some(a.1)).cmp(&(self.spot_open != Some(b.1))).then(a.0.y.total_cmp(&b.0.y)).then(a.1.cmp(&b.1)));
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::new("tt stop labels"))).with_clip_rect(view);
        let pointer = ctx.pointer_hover_pos().filter(|_| self.picking);
        let mut drawn: Vec<(egui::Rect, Under)> = Vec::new();
        for (at, spot, v) in show {
            let stop = |id: i64| v.iter().find(|s| s.id == id).copied();
            let ids: Vec<i64> = v.iter().map(|s| s.id).collect();
            let (ids, mine) = own_first(&ids, &own, &stations, &self.lines_at);
            let many = self.stops.iter().filter(|s| s.spot == spot).count();
            let listed = self.picking && self.spot_open == Some(spot) && many > 1;
            // each label: what it stands for, its text, whether it is the trip's or its line's
            let mut rows: Vec<(Under, String, bool)> = Vec::new();
            let full = if many == 1 || !self.picking { ids.len() } else { mine };
            for s in ids[..full].iter().filter_map(|id| stop(*id)) {
                let k = stations.iter().position(|id| *id == s.id);
                let mut text = match k {
                    Some(k) => format!("{}. {}", k + 1, s.name.trim()),
                    None => s.name.trim().to_string(),
                };
                if many > 1 {
                    let whose = match (own.is_empty(), self.lines_at.get(&s.id).is_some_and(|l| l.iter().any(|x| x.eq_ignore_ascii_case(&own)))) {
                        (false, true) => format!("{} {own}", tr("the stop of line", "остановка линии")),
                        _ => tr("the stop of this trip", "остановка этого рейса").into(),
                    };
                    text += &format!("\n{whose} · {} {}", tr("no.", "№"), s.id);
                }
                for t in self.told(s, &own) {
                    text += &format!("\n{t}");
                }
                rows.push((Under::Stop(s.id), text, k.is_some() || many > 1));
            }
            let others = ids.len() - full;
            if others > 0 {
                let text = match (listed, mine) {
                    (true, _) => tr("Fewer", "Свернуть").to_string(),
                    (false, 0) => {
                        let none = if own.is_empty() { String::new() } else { format!(", {} {own}", tr("none of line", "ни одной линии")) };
                        format!("{}\n{} {}{none}", v[0].name.trim(), others, tr("stops here", "ост. здесь"))
                    }
                    (false, _) => format!("+{others} {}", tr("more", "ещё")),
                };
                rows.push((Under::Spot(spot), text, false));
                if listed {
                    for s in ids[full..].iter().filter_map(|id| stop(*id)) {
                        let lines = self.lines_at.get(&s.id).map(|l| l.join(", ")).unwrap_or_else(|| tr("no route", "линий нет").into());
                        let people = if self.show_people { format!(" · {}", people(&s.people)) } else { String::new() };
                        rows.push((Under::Stop(s.id), format!("{} {} · {lines}{people}", tr("no.", "№"), s.id), false));
                    }
                }
            }
            let laid: Vec<_> = rows
                .into_iter()
                .map(|(under, text, own)| {
                    let wide = if listed { 420.0 } else { 230.0 };
                    let galley = painter.layout(text, egui::FontId::proportional(11.5), pal().text_strong, wide);
                    let size = galley.size() + Vec2::new(10.0, 6.0);
                    (under, galley, size, own)
                })
                .collect();
            // (one block, its first label beside the stop, a long one moved up into sight)
            let size = Vec2::new(laid.iter().map(|x| x.2.x).fold(0.0, f32::max), laid.iter().map(|x| x.2.y).sum());
            let first = laid.first().map_or(0.0, |x| x.2.y);
            let mut block = egui::Rect::from_min_size(at + Vec2::new(16.0, -first / 2.0), size);
            if listed {
                let up = (block.bottom() - view.bottom() + 4.0).clamp(0.0, (block.top() - view.top() - 4.0).max(0.0));
                block = block.translate(Vec2::new(0.0, -up));
            }
            let block = place(&drawn, block);
            let mark = if laid.iter().any(|x| x.3) { pal().accent } else { pal().text_dim };
            painter.line_segment([at, egui::pos2(block.left(), block.top() + 9.0)], egui::Stroke::new(1.0, mark));
            painter.circle_filled(at, 2.5, mark);
            let mut top = block.top();
            for (under, galley, size, own) in laid {
                let rect = egui::Rect::from_min_size(egui::pos2(block.left(), top), if many > 1 && listed { Vec2::new(block.width(), size.y) } else { size });
                top += size.y;
                let hot = pointer.is_some_and(|p| rect.contains(p));
                let edge = if hot || own { pal().accent } else { pal().text_dim };
                painter.rect_filled(rect, CornerRadius::same(3), pal().window.gamma_multiply(if hot || listed { 1.0 } else { 0.88 }));
                painter.rect_stroke(rect, CornerRadius::same(3), egui::Stroke::new(if hot || (own && many > 1) { 2.0 } else { 1.0 }, edge), egui::StrokeKind::Inside);
                painter.galley(rect.min + Vec2::new(5.0, 3.0), galley, pal().text_strong);
                drawn.push((rect, under));
            }
        }
        self.label_rects = drawn;
    }
}

/// `r` moved down until it covers none of those drawn.
fn place<T>(drawn: &[(egui::Rect, T)], mut r: egui::Rect) -> egui::Rect {
    // (each step goes past one of them, so it ends)
    while let Some((o, _)) = drawn.iter().find(|(o, _)| o.expand(1.0).intersects(r)) {
        r = r.translate(Vec2::new(0.0, o.bottom() + 3.0 - r.top()));
    }
    r
}

/// The gap of the list a drop at height `y` falls into.
fn gap_at(rows: &[egui::Rect], y: f32) -> usize {
    rows.iter().filter(|r| r.center().y < y).count()
}

/// The grip a row is dragged by.
fn grip(ui: &mut egui::Ui) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(12.0, 20.0), Sense::click_and_drag());
    let c = if r.hovered() || r.dragged() { pal().text_strong } else { pal().text_dim };
    for y in [-5.0, 0.0, 5.0] {
        for x in [-2.5, 2.5] {
            ui.painter().circle_filled(rect.center() + Vec2::new(x, y), 1.3, c);
        }
    }
    r.on_hover_cursor(egui::CursorIcon::Grab)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_is_dragged_into_a_gap() {
        let mut o = Order::of(&[10, 20, 30, 10]);
        assert!(!o.drag(1, 1) && !o.drag(1, 2) && !o.drag(9, 0), "it stays");
        assert!(o.drag(0, 3));
        assert_eq!((o.stations.clone(), o.from.clone()), (vec![20, 30, 10, 10], vec![Some(1), Some(2), Some(0), Some(3)]));
        assert!(o.drag(3, 0));
        assert_eq!(o.stations, [10, 20, 30, 10]);
        // (a stop called at twice is still told from itself)
        assert_eq!((o.now(3), o.now(0)), (Some(0), Some(3)));
        o.remove(1);
        o.push(40);
        assert_eq!((o.stations.clone(), o.now(1), o.from[3]), (vec![10, 30, 10, 40], None, None));
    }

    #[test]
    fn the_gap_is_the_one_under_the_pointer() {
        let row = |i: usize| egui::Rect::from_min_size(egui::pos2(0.0, i as f32 * 20.0), Vec2::new(100.0, 20.0));
        let rows: Vec<_> = (0..3).map(row).collect();
        assert_eq!([-5.0, 9.0, 11.0, 31.0, 80.0].map(|y| gap_at(&rows, y)), [0, 0, 1, 2, 3]);
        // labels on one spot lie one under the other
        let a = place::<i32>(&[], rows[0]);
        let b = place(&[(a, 1)], rows[0]);
        let c = place(&[(a, 1), (b, 2)], rows[0]);
        assert!(!a.intersects(b) && !b.intersects(c) && !a.intersects(c));
    }

    fn at(id: i64, x: f64, heading: f64) -> MapStop {
        MapStop { tile: (0, 0), id, name: format!("S{id}"), pos: DVec3::new(x, 0.0, 0.0), kind: Default::default(), people: crate::stops::StopSettings::new("", Default::default()), heading, spot: id }
    }

    #[test]
    fn stops_on_one_spot_are_told_from_those_beside() {
        let mut v = vec![at(5, 10.0, 359.0), at(3, 10.0, 1.0), at(4, 10.0, 181.0), at(6, 10.8, 0.0), at(7, 40.0, 0.0), at(8, 10.2, 0.0)];
        same_spot(&mut v);
        // (one points the other way, one stands beside, one alone)
        assert_eq!(v.iter().map(|s| s.spot).collect::<Vec<_>>(), [3, 3, 4, 6, 7, 3]);
    }

    #[test]
    fn the_lines_own_stop_is_first_on_its_spot() {
        let lines: HashMap<i64, Vec<String>> = [(1, vec!["FY02R", "N1"]), (2, vec!["B3"]), (3, vec!["E69", "E69A"]), (4, vec!["E69A"])].into_iter().map(|(k, v)| (k, v.into_iter().map(String::from).collect())).collect();
        let spot = [1, 2, 3, 4, 5];
        assert_eq!(own_first(&spot, "E69", &[], &lines), (vec![3, 1, 2, 4, 5], 1));
        assert_eq!(own_first(&spot, " b3 ", &[], &lines), (vec![2, 1, 3, 4, 5], 1));
        assert_eq!(own_first(&spot, "FY02R", &[1], &lines), (vec![1, 2, 3, 4, 5], 1), "the old stop is its own");
        // the one the trip itself calls at goes before its line's
        assert_eq!(own_first(&spot, "E69", &[5], &lines), (vec![5, 3, 1, 2, 4], 2));
        assert_eq!([one_of(&spot, "E69", &[], &lines), one_of(&spot, "E69", &[5], &lines)], [Some(3), Some(5)]);
    }

    /// Under a roof the line of sight meets the roof well before the stop, nearer to another one:
    /// the stop whose mark is under the cursor is taken all the same.
    #[test]
    fn a_roof_over_the_stops_does_not_move_the_click() {
        let stops = [at(1, 0.0, 30.0), at(2, 6.0, 30.0)];
        let d = DVec3::new(1.0, 0.0, -1.7).normalize();
        // (the eye is west and above: 10 m up, the line is 6 m west of the stop it goes to)
        let (near, far) = (stops[0].pos - d * 90.0, stops[1].pos - d * 90.0);
        assert_eq!(mark_under(&stops, (near, d)), Some(1));
        assert_eq!(mark_under(&stops, (far, d)), Some(2));
        let roof = far + d * ((far.z - 10.0) / -d.z);
        assert!((roof - stops[0].pos).truncate().length() < (roof - stops[1].pos).truncate().length(), "the roof's point is by the other stop");
        assert_eq!(mark_under(&stops, (near + DVec3::Y * 40.0, d)), None);
    }

    #[test]
    fn a_line_without_a_stop_there_is_asked() {
        let lines: HashMap<i64, Vec<String>> = [(1, vec!["N1".to_string()]), (2, vec!["B3".into(), "N1".into()])].into();
        assert_eq!(own_first(&[1, 2], "50", &[9], &lines), (vec![1, 2], 0));
        assert_eq!(one_of(&[1, 2], "50", &[9], &lines), None);
        assert_eq!(one_of(&[1, 2], "", &[], &lines), None, "a trip with no line");
        assert_eq!(one_of(&[1, 2], "N1", &[], &lines), None, "its line calls at two of them");
        assert_eq!(one_of(&[7], "50", &[], &lines), Some(7), "one alone is picked as ever");
    }

    /// The stops on top of one another of the real map (`OPENMAPPER_WAY_MAPS`, its `now`; the
    /// numbers by line: `OPENMAPPER_OWN_STOPS`), nothing written.
    #[test]
    #[ignore]
    fn the_lines_find_their_own_stops_on_the_real_map() {
        let Some(dir) = std::env::var_os("OPENMAPPER_WAY_MAPS").map(std::path::PathBuf::from) else { return };
        let _one = crate::doc::one_map();
        let omsi = crate::timetable::tests::omsi_root().unwrap();
        let roots = Roots { content: omsi.clone(), omsi };
        let mut doc = Document::load_in_place(&roots, &dir.join("now").join("global.cfg")).unwrap();
        let mut ui = TimetableUi::new();
        ui.ensure_net(&doc, Some(&roots));
        let lines = lines_at(&doc.timetable);
        let spot: Vec<i64> = { let s = ui.stops.iter().find(|s| s.id == 75521).unwrap().spot; ui.stops.iter().filter(|x| x.spot == s).map(|x| x.id).collect() };
        for (trip, want) in [("E69-01", 130453), ("B3-01", 130447), ("FY2-02", 75521)] {
            let t = doc.timetable.trip(trip).unwrap();
            let (v, n) = own_first(&spot, &t.line, &t.stations, &lines);
            eprintln!("{trip} (line {}): {} first of {}, {n} its own, a click picks {:?}", t.line.trim(), v[0], v.len(), ui.own_of_spot(&doc.timetable, trip, 75521));
            assert_eq!((v[0], ui.own_of_spot(&doc.timetable, trip, 75521)), (want, Ok(want)));
            // a new trip of the line, with no stop yet
            let line = t.line.clone();
            let new = doc.timetable.add_trip(&line, "New", Vec::new());
            eprintln!("   a new trip of line {}: {:?}", line.trim(), ui.own_of_spot(&doc.timetable, &new, 75521));
            doc.timetable.delete_trip(&new);
        }
        let other = doc.timetable.trips.iter().find(|t| !t.line.trim().is_empty() && !spot.iter().any(|id| lines.get(id).is_some_and(|l| l.iter().any(|x| x.eq_ignore_ascii_case(t.line.trim()))))).unwrap();
        assert!(ui.own_of_spot(&doc.timetable, &other.name, 75521).is_err());
        let alone = ui.stops.iter().filter(|s| ui.stops.iter().filter(|x| x.spot == s.spot).count() == 1).collect::<Vec<_>>();
        assert!(alone.iter().all(|s| ui.own_of_spot(&doc.timetable, &other.name, s.id) == Ok(s.id)));
        eprintln!("line {} has none there: the list opens; {} stops stand alone", other.line.trim(), alone.len());
        // every line's own number
        let Some(list) = std::env::var_os("OPENMAPPER_OWN_STOPS").and_then(|p| std::fs::read_to_string(p).ok()) else { return };
        let (mut right, mut wrong) = (0, Vec::new());
        for l in list.lines().skip(1) {
            let v: Vec<&str> = l.trim().rsplitn(6, ',').collect();
            let (Some(line), Ok(own), Ok(on)) = (l.split(',').next(), v[3].parse::<i64>(), v[2].parse::<i64>()) else { continue };
            let spot: Vec<i64> = ui.stops.iter().find(|s| s.id == on).map(|s| ui.stops.iter().filter(|x| x.spot == s.spot).map(|x| x.id).collect()).unwrap_or_default();
            if spot.contains(&own) && own_first(&spot, line, &[], &lines).0[0] == own && one_of(&spot, line, &[], &lines) == Some(own) { right += 1 } else { wrong.push(format!("{line} {own} on {on}: {:?}", one_of(&spot, line, &[], &lines))) }
        }
        eprintln!("own stop numbers: {right} found by the line's name, {} not: {wrong:?}", wrong.len());
    }

    #[test]
    fn a_stop_is_told_from_another_on_its_spot() {
        let s = |on: &str, least: &str, off: &str| crate::stops::StopSettings::read(&["A".into(), on.into(), least.into(), off.into()]);
        assert!(people(&s("50", "30", "50")).contains("30–50"));
        assert!(people(&s("50", "30", "0")).contains(tr("boarding only", "только посадка")));
        assert!(people(&s("0", "0", "50")).contains(tr("alighting only", "только высадка")));
        let trip = |name: &str, line: &str, st: &[i64]| Trip { name: name.into(), line: line.into(), stations: st.to_vec(), ..Default::default() };
        let mut tt = Timetable::default();
        tt.trips = vec![trip("a", "N10", &[1, 2]), trip("b", "N2", &[1]), trip("c", "2", &[1, 1]), trip("d", "n2", &[1]), trip("e", "", &[1])];
        let at = lines_at(&tt);
        assert_eq!((at[&1].clone(), at[&2].clone()), (vec!["2".to_string(), "N2".into(), "N10".into()], vec!["N10".to_string()]));
    }
}
