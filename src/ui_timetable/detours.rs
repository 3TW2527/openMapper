//! Where the map's trips drive further than the shortest way allowed between two stops: a list to
//! go through, nothing more. A detour can be right, so none is called a mistake.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};

use super::*;
use crate::timetable::steer::{self, Detour};

/// The list, and the search for it while it runs.
#[derive(Default)]
pub(super) struct Detours {
    pub open: bool,
    search: Option<(Receiver<Vec<Detour>>, Arc<AtomicUsize>, usize)>,
    found: Option<Vec<Detour>>,
    /// The timetable's count of changes and the roads it was made for.
    made: (u64, u64),
    chosen: Option<usize>,
}

impl TimetableUi {
    /// The button that opens the list.
    pub(super) fn detours_button(&self, ui: &mut egui::Ui) -> bool {
        ui.button(icons::labelled(Icon::Route, tr("Detours…", "Крюки…"))).on_hover_text(tr("Where the map's trips drive further than the shortest way allowed between two stops. It only lists them", "Где рейсы карты едут дальше кратчайшего разрешённого пути между двумя остановками. Это только список")).clicked()
    }

    /// The search begun anew, off the window's thread.
    fn look_for_detours(&mut self, doc: &Document) {
        let Some(find) = self.finder(doc) else { return };
        let (tx, rx) = channel();
        let done = Arc::new(AtomicUsize::new(0));
        let count = done.clone();
        self.detours.made = (doc.timetable.edit, self.net_key);
        (self.detours.found, self.detours.chosen) = (None, None);
        self.detours.search = Some((rx, done, find.tt.trips.len()));
        std::thread::spawn(move || {
            let (mut known, mut out) = (HashMap::new(), Vec::new());
            for t in &find.tt.trips {
                if t.stations.len() >= 2 {
                    out.extend(steer::detours(&find.net, &t.name, &find.way(t), &t.stations, &mut known));
                }
                count.fetch_add(1, Ordering::Relaxed);
            }
            out.sort_by(|a, b| (b.now - b.could).total_cmp(&(a.now - a.could)).then(a.trip.cmp(&b.trip)).then(a.after.cmp(&b.after)));
            let _ = tx.send(out);
        });
    }

    pub(super) fn detours_window(&mut self, ctx: &egui::Context, ed: &Editor, actions: &mut Vec<Action>) {
        if !self.detours.open {
            return;
        }
        let Some(doc) = ed.doc.as_ref() else { return };
        if self.detours.search.is_none() && self.detours.found.is_none() {
            self.look_for_detours(doc);
        }
        if let Some((rx, _, _)) = &self.detours.search {
            match rx.try_recv() {
                Ok(v) => {
                    self.detours.found = Some(v);
                    self.detours.search = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Err(_) => (self.detours.found, self.detours.search) = (Some(Vec::new()), None),
            }
        }
        let (mut open, mut again, mut go) = (true, false, None);
        egui::Window::new(icons::labelled(Icon::Route, tr("Detours of the map", "Крюки на карте"))).id(egui::Id::new("tt detours")).open(&mut open).default_pos([600.0, 120.0]).default_size([620.0, 460.0]).show(ctx, |ui| {
            ui.label(RichText::new(tr("Pieces between two stops that are longer than the shortest way allowed. A detour can be right: a bus may have to turn because a road ends behind the junction, or is to keep off a street. Nothing is changed here; a click goes there.", "Участки между двумя остановками длиннее кратчайшего разрешённого пути. Крюк может быть верным: автобусу приходится развернуться, потому что дорога кончается за перекрёстком, или он объезжает улицу. Здесь ничего не меняется; щелчок переносит туда.")).small().color(pal().text_dim));
            if let Some((_, done, n)) = &self.detours.search {
                let k = done.load(Ordering::Relaxed);
                ui.add(egui::ProgressBar::new(k as f32 / (*n).max(1) as f32).text(format!("{k} / {n} {}", tr("trips", "рейсов"))));
                return;
            }
            let Some(list) = &self.detours.found else { return };
            ui.horizontal(|ui| {
                ui.label(format!("{} {}", list.len(), tr("places", "мест")));
                again = ui.button(icons::labelled(Icon::Refresh, tr("Look again", "Искать снова"))).clicked();
                if self.detours.made != (doc.timetable.edit, self.net_key) {
                    ui.label(RichText::new(tr("The map was changed since", "Карта с тех пор изменилась")).small().color(pal().warn));
                }
            });
            ui.separator();
            let row = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row, list.len(), |ui, range| {
                for i in range {
                    let d = &list[i];
                    let name = |id: i64| self.stop_name(&doc.timetable, id).trim().to_string();
                    let text = format!("{:.0} m   {}   ({:.0} m, {} {:.0} m)   {} » {}", d.now - d.could, d.trip, d.now, tr("could be", "можно"), d.could, name(d.from), name(d.to));
                    if ui.add(egui::Button::selectable(self.detours.chosen == Some(i), text).truncate()).clicked() {
                        go = Some(i);
                    }
                }
            });
        });
        self.detours.open = open;
        if again {
            self.look_for_detours(doc);
        }
        if let Some((i, d)) = go.and_then(|i| Some((i, self.detours.found.as_ref()?.get(i)?.clone()))) {
            self.detours.chosen = Some(i);
            if doc.timetable.trip(&d.trip).is_some() {
                if ed.classic.on {
                    actions.push(Action::ClassicTrip(d.trip.clone()));
                } else {
                    self.open_trip(&d.trip);
                }
            }
            let at = |id: i64| self.stops.iter().find(|s| s.id == id).map(|s| s.pos.truncate());
            if let (Some(a), Some(b)) = (at(d.from), at(d.to)) {
                actions.push(Action::LookAt((a + b) / 2.0));
            }
        }
    }
}
