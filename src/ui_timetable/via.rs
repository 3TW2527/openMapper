//! The waypoints of a trip whose way is found by itself: paths clicked in the view that the way
//! between two stops must take. (A way picked by hand is led over the path at once, see
//! [`super::way`].)

use super::*;
use crate::timetable::via::Via;

impl TimetableUi {
    /// The trip's way is found by itself, a waypoint steers it: it is not picked by hand, nor the
    /// track of a trip read from its file (that one is never found anew for a click).
    pub(super) fn steered(&self, doc: &Document, name: &str) -> bool {
        !doc.timetable.by_hand(name) && !doc.timetable.authored(name) && self.shown.as_ref().is_some_and(|s| s.0.eq_ignore_ascii_case(name) && s.3.ok() && s.3.stops.len() >= 2)
    }

    /// The path `l` made a waypoint of a way found by itself, between the stops where it is the
    /// least way round, or no longer one. False: no road leads to it.
    pub(super) fn toggle_via(&mut self, doc: &mut Document, name: &str, l: usize) -> bool {
        let (Some(net), Some((_, _, _, r))) = (&self.net, &self.shown) else { return false };
        let path = net.lanes[l].key;
        let mut v = doc.timetable.vias(name);
        let n = v.len();
        v.retain(|x| x.path != path);
        if v.len() == n {
            let stops: Vec<usize> = r.stops.iter().map(|s| s.0).collect();
            let Some(e) = crate::timetable::way::over(net, &r.lanes, l, &stops, true) else { return false };
            // (the lanes before the path clicked are the way's own, or lead from it)
            let from = e.lanes[..e.at].iter().rev().find_map(|x| r.lanes.iter().position(|y| y == x)).unwrap_or(0);
            let after = stops.iter().filter(|s| **s <= from).count().clamp(1, stops.len() - 1) - 1;
            let Some(&stop) = doc.timetable.trip(name).and_then(|t| t.stations.get(after)) else { return false };
            // (in driving order among those after the same stop)
            let place = |p: &crate::timetable::network::PathKey| net.by_key.get(p).and_then(|l| r.lanes.iter().position(|x| l.contains(x)));
            let k = v.iter().position(|x| x.after > after || (x.after == after && place(&x.path).is_some_and(|k| k > from))).unwrap_or(v.len());
            v.insert(k, Via { after, stop, path });
        }
        doc.timetable.set_vias(name, v);
        true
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
    }
}
