//! A trip's waypoints in the Lines window: paths clicked in the view that the way between two
//! stops must take, the rest of it still found by itself.

use super::*;
use crate::timetable::via::Via;

/// How near a click must be to a path (m).
const REACH: f64 = 8.0;

impl TimetableUi {
    /// A click in the view while waypoints are picked: the path under it is one of the way on
    /// from stop `i`, or no longer.
    pub(super) fn click_via(&mut self, ed: &mut Editor, i: usize) {
        ed.show_lanes = true;
        let Some((_, at)) = ed.picked.take() else { return };
        let (Some(p), Some(name), Some(net)) = (at, self.trip.clone(), &self.net) else { return };
        let Some(doc) = ed.doc.as_mut() else { return };
        let ways = self.ways.get(&lower(&name)).copied().or_else(|| self.shown.as_ref().filter(|s| s.0 == name).and_then(|s| s.3.ways)).unwrap_or(Ways::Road);
        let Some(l) = crate::timetable::way::lane_at(net, p, REACH, ways, doc.global.left_hand_traffic) else {
            ed.toasts.push(crate::editor::Toast { text: tr("No path there: click a lane of a road (View > AI lanes shows them)", "Здесь нет пути: кликните по полосе дороги (Вид > Полосы ИИ показывает их)").into(), at: std::time::Instant::now(), error: true });
            return;
        };
        let Some(&stop) = doc.timetable.trip(&name).and_then(|t| t.stations.get(i)) else { return };
        let path = net.lanes[l].key;
        let mut v = doc.timetable.vias(&name);
        let n = v.len();
        v.retain(|x| !(x.after == i && x.path == path));
        if v.len() == n {
            v.push(Via { after: i, stop, path });
        }
        doc.timetable.set_vias(&name, v);
    }

    /// The waypoints after stop `i`, below its row.
    pub(super) fn via_rows(&mut self, ui: &mut egui::Ui, tt: &mut Timetable, trip: &str, i: usize, actions: &mut Vec<Action>) {
        let all = tt.vias(trip);
        let mut drop = None;
        for (k, v) in all.iter().enumerate().filter(|(_, v)| v.after == i) {
            let lane = self.net.as_ref().and_then(|net| net.by_key.get(&v.path)?.first().map(|&l| net.lanes[l].point_at(net.lanes[l].length() / 2.0)));
            ui.horizontal(|ui| {
                ui.add_space(26.0);
                let text = format!("{} {} · {} {}", tr("via path", "через путь"), v.path.id, tr("path", "путь"), v.path.path);
                let text = if lane.is_some() { text } else { format!("{text} ({})", tr("not on the map", "нет на карте")) };
                ui.label(coloured(icons::labelled(Icon::Junction, &text), if lane.is_some() { pal().text } else { pal().warn }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if small_button(ui, Icon::Delete, tr("Take out", "Убрать")) {
                        drop = Some(k);
                    }
                    if let Some(p) = lane {
                        if small_button(ui, Icon::Focus, tr("Show on the map", "Показать на карте")) {
                            actions.push(Action::LookAt(p.truncate()));
                        }
                    }
                });
            });
        }
        if let Some(k) = drop {
            let mut v = all;
            v.remove(k);
            tt.set_vias(trip, v);
        }
        if self.via_edit == Some(i) {
            ui.horizontal(|ui| {
                ui.add_space(26.0);
                if ui.add(egui::Button::selectable(true, tr("Done", "Готово"))).clicked() {
                    self.via_edit = None;
                }
                ui.add(egui::Label::new(RichText::new(tr("Click the path the way must take; several in driving order. Click one again to take it out.", "Щёлкните путь, по которому нужно проехать; несколько: по порядку движения. Повторный щелчок убирает.")).small().color(pal().accent)).wrap());
            });
        }
    }
}
