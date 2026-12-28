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
    fn label_switches(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Show at the stops", "Показывать у остановок")).small().color(pal().text_dim));
            let mut people = !self.hide_people;
            let mut lines = !self.hide_lines;
            ui.checkbox(&mut people, tr("Passengers", "Пассажиры")).on_hover_text(tr("How many wait at each stop and get off there, in the list and on the map", "Сколько людей ждёт на остановке и выходит, в списке и на карте"));
            ui.checkbox(&mut lines, tr("Other routes", "Другие линии")).on_hover_text(tr("Which other lines call at each stop, in the list and on the map", "Какие ещё линии останавливаются здесь, в списке и на карте"));
            (self.hide_people, self.hide_lines) = (!people, !lines);
        });
    }

    /// The lines at the stops read again, now and then.
    pub(super) fn read_lines(&mut self, tt: &Timetable) {
        if self.hide_lines || self.lines_read.is_some_and(|t| t.elapsed().as_secs_f32() < LINES_EVERY) {
            return;
        }
        self.lines_at = lines_at(tt);
        self.lines_read = Some(std::time::Instant::now());
    }

    /// The other lines at a stop, the trip's own left out (None: switched off).
    fn others_at(&self, id: i64, own: &str) -> Option<String> {
        if self.hide_lines {
            return None;
        }
        let v: Vec<&str> = self.lines_at.get(&id).into_iter().flatten().map(|s| s.as_str()).filter(|s| !s.eq_ignore_ascii_case(own.trim())).collect();
        Some(if v.is_empty() { tr("no other routes", "других линий нет").into() } else { v.join(", ") })
    }

    /// What is told of a stop, a line each.
    pub(super) fn told(&self, s: &MapStop, own: &str) -> Vec<String> {
        let people = (!self.hide_people).then(|| people(&s.people));
        people.into_iter().chain(self.others_at(s.id, own)).collect()
    }

    /// The trip's stops: dragged into order, taken out, shown on the map. The list as it is
    /// after this frame's edit, if there was one.
    pub(super) fn stop_rows(&mut self, ui: &mut egui::Ui, tt: &mut Timetable, name: &str, actions: &mut Vec<Action>) -> Option<Order> {
        let Some((stations, own)) = tt.trip(name).map(|t| (t.stations.clone(), t.line.clone())) else { return None };
        self.read_lines(tt);
        self.label_switches(ui);
        let n = stations.len();
        let hand = tt.by_hand(name);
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
                    let mut text = self.stop_name(tt, id);
                    if stop.is_none() {
                        text = format!("{text} ({})", tr("not on the map", "нет на карте"));
                    }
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
                            let r = ui.add(egui::Label::new(RichText::new(text).color(c)).truncate().selectable(false).sense(Sense::click_and_drag())).on_hover_text(format!("ID {id}")).on_hover_cursor(egui::CursorIcon::Grab);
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
            rows.push(row.response.rect);
            if !hand && i + 1 < n {
                self.via_rows(ui, tt, name, i, actions);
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
            tt.vias_without_stop(name, i);
            order.remove(i);
            changed = true;
        }
        if n == 0 {
            ui.label(RichText::new(tr("No stops yet: Pick stops on the map, or Add stop… below.", "Остановок пока нет: «Выбрать на карте» или «Добавить…» ниже.")).color(pal().text_dim));
        }
        changed.then_some(order)
    }

    /// The label under the pointer: its stop (a click there picks it, where several stops lie
    /// on one spot).
    pub(super) fn label_under(&self, at: egui::Pos2) -> Option<i64> {
        self.label_rects.iter().rev().find(|(r, _)| r.contains(at)).map(|x| x.1)
    }

    /// The labels beside the stops in the view: those that can be picked, else the trip's own.
    pub fn paint_labels(&mut self, ctx: &egui::Context, ed: &Editor, cam: &crate::camera::Camera, view: egui::Rect) {
        self.label_rects.clear();
        if (!self.open && !self.beside(ed)) || (self.hide_people && self.hide_lines) {
            return;
        }
        let Some(trip) = ed.doc.as_ref().and_then(|d| d.timetable.trip(self.trip.as_deref()?)) else { return };
        let own = trip.line.clone();
        let stations = trip.stations.clone();
        let mut show: Vec<(egui::Pos2, &MapStop, Option<usize>)> = self
            .stops
            .iter()
            .filter_map(|s| {
                let k = stations.iter().position(|id| *id == s.id);
                if !(self.picking && cam.distance < LABELS_FROM || k.is_some() && cam.distance < LABELS_FROM * 2.0) {
                    return None;
                }
                let (x, y) = crate::selection::project(cam, s.pos + DVec3::Z * 0.3, view.width(), view.height())?;
                let at = view.min + Vec2::new(x, y);
                view.contains(at).then_some((at, s, k))
            })
            .collect();
        let mid = view.center();
        show.sort_by(|a, b| a.0.distance(mid).total_cmp(&b.0.distance(mid)));
        show.truncate(MOST);
        show.sort_by(|a, b| a.0.y.total_cmp(&b.0.y).then(a.1.id.cmp(&b.1.id)));
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::new("tt stop labels"))).with_clip_rect(view);
        let pointer = ctx.pointer_hover_pos().filter(|_| self.picking);
        let mut drawn: Vec<(egui::Rect, i64)> = Vec::new();
        for (at, s, k) in show {
            let mut text = match k {
                Some(k) => format!("{}. {}", k + 1, s.name.trim()),
                None => s.name.trim().to_string(),
            };
            for t in self.told(s, &own) {
                text += &format!("\n{t}");
            }
            let galley = painter.layout(text, egui::FontId::proportional(11.5), pal().text_strong, 230.0);
            let size = galley.size() + Vec2::new(10.0, 6.0);
            let rect = place(&drawn, egui::Rect::from_min_size(at + Vec2::new(16.0, -size.y / 2.0), size));
            let hot = pointer.is_some_and(|p| rect.contains(p));
            let edge = if hot || k.is_some() { pal().accent } else { pal().text_dim };
            painter.line_segment([at, egui::pos2(rect.left(), rect.top() + 9.0)], egui::Stroke::new(1.0, edge));
            painter.circle_filled(at, 2.5, edge);
            painter.rect_filled(rect, CornerRadius::same(3), pal().window.gamma_multiply(if hot { 1.0 } else { 0.88 }));
            painter.rect_stroke(rect, CornerRadius::same(3), egui::Stroke::new(if hot { 2.0 } else { 1.0 }, edge), egui::StrokeKind::Inside);
            painter.galley(rect.min + Vec2::new(5.0, 3.0), galley, pal().text_strong);
            drawn.push((rect, s.id));
        }
        self.label_rects = drawn;
    }
}

/// `r` moved down until it covers none of those drawn.
fn place(drawn: &[(egui::Rect, i64)], mut r: egui::Rect) -> egui::Rect {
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
        let a = place(&[], rows[0]);
        let b = place(&[(a, 1)], rows[0]);
        let c = place(&[(a, 1), (b, 2)], rows[0]);
        assert!(!a.intersects(b) && !b.intersects(c) && !a.intersects(c));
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
