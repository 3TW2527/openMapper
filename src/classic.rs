//! "OMSI classic": the editor worked the way OMSI 2's own one is. One panel of tabs on the
//! right with the names its users know, the open tab saying what a click takes, N putting a
//! new thing on the mouse, R turning it, Ctrl docking it. This file keeps what the mode
//! remembers; what it does in the view is in `editor/classic.rs`, its panel in
//! `ui/classic_panel.rs`. Everything openMapper does by itself starts switched off here and is a
//! switch in the tab it belongs to.

use std::collections::BTreeSet;

use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

use crate::doc::{Sel, TileKey};
use crate::i18n::tr;
use crate::install::SnapBar;

/// The tabs of the panel, as OMSI 2's editor has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Tab {
    Tile,
    #[default]
    Objects,
    Splines,
    Terrain,
    TrafficRules,
    TracksTrips,
    StationLinks,
    SplineExport,
    SignalRoutes,
    Priority,
    Chrono,
}

impl Tab {
    pub const ALL: [Tab; 11] = [Tab::Tile, Tab::Objects, Tab::Splines, Tab::Terrain, Tab::TrafficRules, Tab::TracksTrips, Tab::StationLinks, Tab::SplineExport, Tab::SignalRoutes, Tab::Priority, Tab::Chrono];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Tile => "Tile",
            Tab::Objects => "Objects",
            Tab::Splines => "Splines",
            Tab::Terrain => "Terrain",
            Tab::TrafficRules => "Traffic Rules",
            Tab::TracksTrips => "Tracks & Trips",
            Tab::StationLinks => "Station Links",
            Tab::SplineExport => "Spline-Exp.",
            Tab::SignalRoutes => "Signal Rts",
            Tab::Priority => "Prior.",
            Tab::Chrono => "Chrono",
        }
    }

    /// What the mouse and keys do in the view while it is open (the status bar).
    pub fn hint(self) -> &'static str {
        match self {
            Tab::Objects | Tab::Splines => tr("Click: select. N: new one of the type chosen. R: turn, G: move, click to finish. Ctrl: dock a spline (F9: its other end). Del: delete", "Щелчок: выбор. N: новый выбранного типа. R: поворот, G: перенос, щелчок завершает. Ctrl: пристыковать сплайн (F9: другим концом). Del: удалить"),
            Tab::Tile => tr("Click a tile to go to it: the buttons work on the tile in the middle of the view", "Щёлкните тайл, чтобы перейти к нему: кнопки действуют на тайл в середине вида"),
            Tab::Terrain => tr("Hold the left button: the chosen brush works on the ground", "Держите левую кнопку: выбранная кисть работает по земле"),
            Tab::StationLinks => tr("Choose what a click sets on the right, then click it in the view", "Выберите справа, что задаёт щелчок, и щёлкните в виде"),
            Tab::SplineExport => tr("Click splines to put them on the list or take them off", "Щёлкайте сплайны, чтобы добавить их в список или убрать"),
            Tab::Priority => tr("Yellow: priority 1. Red: priority 2. A click does what is chosen on the right", "Жёлтые: приоритет 1. Красные: приоритет 2. Щелчок делает то, что выбрано справа"),
            _ => tr("Click: select. The rest is in the tab on the right", "Щелчок: выбор. Остальное на вкладке справа"),
        }
    }

    /// The name used in `OPENMAPPER_CLASSIC` (checks without a person at the screen).
    pub fn id(self) -> &'static str {
        match self {
            Tab::Tile => "tile",
            Tab::Objects => "objects",
            Tab::Splines => "splines",
            Tab::Terrain => "terrain",
            Tab::TrafficRules => "rules",
            Tab::TracksTrips => "trips",
            Tab::StationLinks => "links",
            Tab::SplineExport => "export",
            Tab::SignalRoutes => "signals",
            Tab::Priority => "priority",
            Tab::Chrono => "chrono",
        }
    }

    pub fn of(id: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|t| t.id() == id)
    }

    /// What a click in the view may take while this tab is open: `Some(true)` splines only,
    /// `Some(false)` objects only, `None` either.
    pub fn takes(self) -> Option<bool> {
        match self {
            Tab::Objects => Some(false),
            Tab::Splines | Tab::SplineExport => Some(true),
            _ => None,
        }
    }
}

/// What the user chose in the mode's tabs, kept in the settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// The type lists show everything installed, not only what the map has or was loaded.
    pub all_types: bool,
    /// N takes any type of the chosen one's folder.
    pub random: bool,
    /// A new signal head takes its light from the crossing beside it.
    pub link_heads: bool,
    /// A bus stop put down by a road gets a twin across it.
    pub both_sides: bool,
    /// Things at an absolute height go onto the surface under them when they are moved.
    pub abs_on_ground: bool,
    /// Complete to: the widest curve it may lay (m).
    pub max_radius: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options { all_types: false, random: false, link_heads: false, both_sides: false, abs_on_ground: false, max_radius: 100.0 }
    }
}

/// The status bar's switches the first time the mode is on: nothing is done by itself.
pub fn quiet_switches() -> SnapBar {
    SnapBar { auto_align: false, auto_adapt: false, auto_junction: false, auto_switch: false, auto_terrain: false, ..SnapBar::default() }
}

/// A new thing on the mouse: it follows until a click or Enter leaves it there; Esc takes it
/// away again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    /// The history before it was made, so making and placing it are one step.
    pub mark: u64,
    pub id: i64,
    /// It has been taken hold of (it waits a frame where its size is still being made).
    pub follows: bool,
    /// It was let go: what is done to it by itself (if that is switched on) comes next.
    pub placed: bool,
    /// The object it is a clone of, until its height over the surface there was measured.
    pub like: Option<i64>,
    /// How far over the surface it stands (m): as far as the one it is a clone of.
    pub lift: f64,
}

/// The shape the next spline is made with: that of the one selected last.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub length: f64,
    pub radius: f64,
    pub heading: f64,
    pub mirror: bool,
}

impl Default for Shape {
    fn default() -> Self {
        Shape { length: 20.0, radius: 0.0, heading: 0.0, mirror: false }
    }
}

/// The free end Ctrl holds a spline on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dock {
    /// The spline there, to be linked: (tile, IDCode, at its end). None: an object's point, or
    /// a spline of another kind beside whose line the held one lies.
    pub spline: Option<(TileKey, i64, bool)>,
    /// The held spline's own end is there, not its start.
    pub by_end: bool,
    /// Rise per metre going on from there.
    pub slope: f64,
}

/// A button that waits for a click in the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// The spline this one is to go on from.
    NewParent,
    /// The object whose point the start (or the end: true) goes to.
    AlignTo(bool),
    /// The spline Complete to runs to.
    CompleteTo,
    /// The object the selected one hangs on.
    AttachTo,
}

impl Pick {
    pub fn hint(self) -> &'static str {
        match self {
            Pick::NewParent => tr("Click the spline this one is to go on from (Esc: leave it)", "Щёлкните сплайн, который этот должен продолжать (Esc: отмена)"),
            Pick::AlignTo(_) => tr("Click the object this end is to meet (Esc: leave it)", "Щёлкните объект, с которым должен сойтись этот конец (Esc: отмена)"),
            Pick::CompleteTo => tr("Click the spline to complete to, near the end meant (Esc: leave it)", "Щёлкните сплайн, до которого достроить, у нужного конца (Esc: отмена)"),
            Pick::AttachTo => tr("Click the object it is to hang on (Esc: leave it)", "Щёлкните объект, на который его повесить (Esc: отмена)"),
        }
    }
}

/// What a click does while the Prior. tab is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Priority {
    /// It selects, as everywhere.
    #[default]
    Select,
    /// The object clicked takes the priority chosen.
    Direct,
    /// Every object in a circle round the click takes it.
    Circle,
}

/// The types of one kind on the map, worked out again when the map changes.
#[derive(Default)]
pub struct Used {
    pub rev: Option<u64>,
    pub objects: BTreeSet<String>,
    pub splines: BTreeSet<String>,
}

pub struct Classic {
    pub on: bool,
    pub tab: Tab,
    pub options: Options,
    /// "Alt. View Control" is on (the settings say so; shown in the menu).
    pub alt_view: bool,
    /// The middle of the view: the tile it is on is the current one.
    pub centre: DVec2,
    /// Types loaded into the lists besides those the map uses (as the map names them).
    pub loaded_objects: BTreeSet<String>,
    pub loaded_splines: BTreeSet<String>,
    pub used: Used,
    /// The selection last frame: a new one makes its type the current one.
    pub last: Option<Sel>,
    /// The type lists scroll to the current type.
    pub reveal: bool,
    pub held: Option<Held>,
    pub shape: Shape,
    /// The object type taken from the selection: while it is still the current one, N clones
    /// the selected object.
    pub taken: Option<String>,
    pub dock: Option<Dock>,
    /// Where the pointer was when Ctrl last held it on `dock`.
    pub dock_at: DVec2,
    /// F9: the held spline docks by its other end.
    pub flip: bool,
    pub pick: Option<Pick>,
    /// The splines of the Spline-Exp. tab.
    pub export: Vec<(TileKey, i64)>,
    /// Where the surface under the cursor was met last (the held thing stands there).
    pub surface: Option<DVec3>,
    /// The Station Links tab takes the next clicks, and the last one it was given: what was
    /// under the pointer, and where.
    pub wants_click: bool,
    pub clicked: Option<(Option<Sel>, Option<DVec3>)>,
    /// The Prior. tab: the priority it gives, how, and the circle (m).
    pub priority: u8,
    pub priority_by: Priority,
    pub priority_radius: f64,
    /// Where the things being moved were last frame (`Options::abs_on_ground`).
    pub was: Vec<(i64, DVec2)>,
    /// The tool and the tab at the last frame: a tool chosen elsewhere brings its tab up.
    pub seen: Option<(crate::editor::Tool, Tab)>,
}

impl Default for Classic {
    fn default() -> Self {
        Classic {
            on: false,
            tab: Tab::default(),
            options: Options::default(),
            alt_view: false,
            centre: DVec2::ZERO,
            loaded_objects: BTreeSet::new(),
            loaded_splines: BTreeSet::new(),
            used: Used::default(),
            last: None,
            reveal: false,
            held: None,
            shape: Shape::default(),
            taken: None,
            dock: None,
            dock_at: DVec2::ZERO,
            flip: false,
            pick: None,
            export: Vec::new(),
            surface: None,
            wants_click: false,
            clicked: None,
            priority: 1,
            priority_by: Priority::default(),
            priority_radius: 20.0,
            was: Vec::new(),
            seen: None,
        }
    }
}

/// A type file as every list here keeps it: backslashes, as map files name it.
pub fn type_key(rel: &str) -> String {
    rel.replace('/', "\\")
}

/// The path of a chosen file below the installation or the content folder, as a map names it.
pub fn rel_below(roots: &[std::path::PathBuf], file: &std::path::Path) -> Option<String> {
    let lower = file.to_string_lossy().replace('/', "\\");
    roots.iter().find_map(|r| {
        let root = r.to_string_lossy().replace('/', "\\");
        let root = root.trim_end_matches('\\');
        let head = lower.get(..root.len())?;
        (head.eq_ignore_ascii_case(root)).then(|| lower[root.len()..].trim_start_matches('\\').to_string())
    })
}

/// Whether OMSI 2's own editor is set to its alternative view control (`[altView]` in its
/// `options.cfg`): the right button turns the view and Shift with it zooms.
pub fn omsi_alt_view(omsi: &std::path::Path) -> bool {
    std::fs::read(omsi.join("options.cfg")).map(|b| has_alt_view(&String::from_utf8_lossy(&b))).unwrap_or(false)
}

fn has_alt_view(text: &str) -> bool {
    text.lines().any(|l| l.trim().eq_ignore_ascii_case("[altview]"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_says_what_a_click_takes() {
        assert_eq!(Tab::Objects.takes(), Some(false));
        assert_eq!(Tab::Splines.takes(), Some(true));
        assert_eq!(Tab::TracksTrips.takes(), None);
        for t in Tab::ALL {
            assert_eq!(Tab::of(t.id()), Some(t));
        }
    }

    #[test]
    fn nothing_is_done_by_itself_at_first() {
        let s = quiet_switches();
        assert!(!s.auto_align && !s.auto_adapt && !s.auto_junction && !s.auto_switch && !s.auto_terrain);
        let o = Options::default();
        assert!(!o.link_heads && !o.both_sides && !o.all_types);
    }

    #[test]
    fn a_chosen_file_is_named_as_a_map_names_it() {
        let roots = [std::path::PathBuf::from("D:\\OMSI 2"), std::path::PathBuf::from("C:/Content/")];
        let of = |p: &str| rel_below(&roots, std::path::Path::new(p));
        assert_eq!(of("d:\\omsi 2\\Splines\\Marcel\\a.sli").as_deref(), Some("Splines\\Marcel\\a.sli"));
        assert_eq!(of("C:/Content/Sceneryobjects/X/b.sco").as_deref(), Some("Sceneryobjects\\X\\b.sco"));
        assert_eq!(of("E:\\elsewhere\\b.sco"), None);
    }

    #[test]
    fn the_alternative_view_is_read_from_omsis_options() {
        assert!(has_alt_view("[x]\r\n1\r\n\r\n[altView]\r\n"));
        assert!(!has_alt_view("[ticketselling]\n0\n"));
    }
}
