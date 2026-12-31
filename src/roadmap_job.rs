//! "Create Roadmap" of the Tile panel: every tile's picture and the one of the whole map
//! (`crate::roadmap`), drawn on a thread of its own from the map as it stands in the editor and
//! written where OMSI's editor writes them, in the map's `texture\\map`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};

use omsi_map::{Terrain, Tile};
use omsi_world::map_index::MapIndex;

use crate::doc::{Document, TileKey};
use crate::i18n::tr;
use crate::install::Roots;
use crate::roadmap::{self, Ground, ObjectInfo, Parts, Whole};

/// Where a map's roadmaps are.
pub fn folder(map: &Path) -> PathBuf {
    map.join("texture").join("map")
}

/// Whether the map has a roadmap already (someone may have worked on it by hand).
pub fn there(map: &Path) -> bool {
    folder(map).join("whole.roadmap.bmp").is_file()
}

/// What came of it.
#[derive(Debug, Default, PartialEq)]
pub struct Made {
    pub tiles: usize,
    /// Types whose files could not be read: what they would draw is missing.
    pub missing: usize,
    pub dir: PathBuf,
}

struct Piece {
    /// Its file, as global.cfg names it.
    file: String,
    tile: Tile,
    terrain: Terrain,
    water: Option<[f32; 4]>,
}

/// The map as it stood when the button was pressed.
pub struct Order {
    dir: PathBuf,
    roots: [PathBuf; 2],
    tiles: BTreeMap<TileKey, Piece>,
    index: Arc<MapIndex>,
}

impl Order {
    pub fn new(doc: &Document, roots: &Roots) -> Order {
        // (the tile as its file has it, without the chrono patches: so OMSI draws it)
        let tiles = doc.tiles.iter().map(|(k, t)| (*k, Piece { file: crate::doc::save::file_of(doc, *k), tile: t.tile.clone(), terrain: t.terrain.clone(), water: t.water })).collect();
        Order { dir: doc.dir.clone(), roots: [roots.content.clone(), roots.omsi.clone()], tiles, index: crate::place::row_index(doc) }
    }

    /// Pictures to draw: each tile's own, and its part of the whole.
    fn steps(&self) -> usize {
        self.tiles.len() * 2
    }

    fn resolve(&self, rel: &str) -> PathBuf {
        let own = omsi_cfg::resolve_path(&self.roots[0], rel);
        if omsi_cfg::vfs::exists(&own) { own } else { omsi_cfg::resolve_path(&self.roots[1], rel) }
    }

    /// Draw and write them all, counting in `done`.
    pub fn run(self, done: &AtomicUsize) -> anyhow::Result<Made> {
        let (parts, missing) = self.parts();
        let out = folder(&self.dir);
        std::fs::create_dir_all(&out)?;
        let mut whole = Whole::new(self.tiles.keys().copied()).ok_or_else(|| anyhow::anyhow!("no tiles"))?;
        // (one after the other: Windows' drawing calls wait for each other on several threads)
        for (&(x, y), piece) in &self.tiles {
            let around: Vec<((i32, i32), &Parts)> = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))).filter_map(|d| Some((d, parts.get(&(x + d.0, y + d.1))?))).collect();
            let ground = Ground { terrain: &piece.terrain, water: piece.water };
            let own = roadmap::draw_tile(roadmap::SINGLE, &ground, &around)?;
            crate::doc::safe::write_atomic(&out.join(format!("{}.roadmap.bmp", piece.file)), &roadmap::bmp(roadmap::SINGLE, roadmap::SINGLE, &own))?;
            done.fetch_add(1, Ordering::Relaxed);
            whole.put((x, y), &roadmap::draw_tile(roadmap::WHOLE, &ground, &around)?);
            done.fetch_add(1, Ordering::Relaxed);
        }
        crate::doc::safe::write_atomic(&out.join("whole.roadmap.bmp"), &whole.to_bmp())?;
        Ok(Made { tiles: self.tiles.len(), missing, dir: out })
    }

    /// The paths and trees of every tile, and how many types could not be read.
    fn parts(&self) -> (BTreeMap<TileKey, Parts>, usize) {
        let mut splines: HashMap<String, Option<Vec<omsi_scenery::PathDef>>> = HashMap::new();
        let mut objects: HashMap<String, Option<Arc<ObjectInfo>>> = HashMap::new();
        let mut parts = BTreeMap::new();
        for (k, piece) in &self.tiles {
            let of = Parts::of_tile(
                &piece.tile,
                &self.index,
                &mut |f| splines.entry(f.to_lowercase()).or_insert_with(|| omsi_scenery::sli::Spline::load(&self.resolve(f)).ok().map(|s| s.paths)).clone(),
                &mut |f| {
                    let read = || {
                        let s = omsi_scenery::sco::SceneryObject::load(&self.resolve(f)).ok()?;
                        Some(Arc::new(ObjectInfo {
                            tree: s.tree.as_ref().map(|t| ((t.1 + t.2) / 2.0, (t.3 + t.4) / 2.0)),
                            attachments: s.attachments.iter().map(omsi_world::map_index::attachment_matrix).collect(),
                            paths: s.paths,
                        }))
                    };
                    objects.entry(f.to_lowercase()).or_insert_with(read).clone()
                },
            );
            parts.insert(*k, of);
        }
        let missing = splines.values().filter(|s| s.is_none()).count() + objects.values().filter(|o| o.is_none()).count();
        (parts, missing)
    }
}

/// One being drawn.
pub struct Job {
    done: Arc<AtomicUsize>,
    steps: usize,
    rx: mpsc::Receiver<anyhow::Result<Made>>,
}

impl Job {
    pub fn start(order: Order) -> std::io::Result<Job> {
        let (tx, rx) = mpsc::channel();
        let done = Arc::new(AtomicUsize::new(0));
        let (count, steps) = (done.clone(), order.steps());
        std::thread::Builder::new().name("roadmap".into()).spawn(move || {
            let _ = tx.send(order.run(&count));
        })?;
        Ok(Job { done, steps, rx })
    }

    /// How far it is, 0 to 100.
    pub fn percent(&self) -> usize {
        self.done.load(Ordering::Relaxed) * 100 / self.steps.max(1)
    }

    /// Its result, once it is through.
    pub fn poll(&self) -> Option<anyhow::Result<Made>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!(tr("the drawing stopped", "рисование прервалось")))),
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// The pictures land where OMSI has them, in its size and format, and the whole is made of
    /// the tiles with the north at the top.
    #[test]
    fn a_roadmap_is_written_as_omsi_writes_it() {
        let dir = std::env::temp_dir().join(format!("openmapper-roadmap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let piece = |file: &str, water| Piece { file: file.into(), tile: Tile::default(), terrain: Terrain::flat(), water };
        let tiles = BTreeMap::from([((0, 0), piece("tile_0_0.map", None)), ((1, 1), piece("tile_1_1.map", Some([1.0; 4])))]);
        let order = Order { dir: dir.clone(), roots: [dir.clone(), dir.clone()], tiles, index: Arc::new(MapIndex::default()) };
        assert!(!there(&dir));
        let done = AtomicUsize::new(0);
        let made = order.run(&done).unwrap();
        assert_eq!((made.tiles, made.missing, done.load(Ordering::Relaxed)), (2, 0, 4));
        assert!(there(&dir));
        let read = |f: &str| std::fs::read(folder(&dir).join(f)).unwrap();
        let (dry, wet, whole) = (read("tile_0_0.map.roadmap.bmp"), read("tile_1_1.map.roadmap.bmp"), read("whole.roadmap.bmp"));
        assert_eq!((dry.len(), &dry[..2]), (54 + 256 * 256 * 4, &b"BM"[..]));
        assert!(dry[54..].chunks_exact(4).all(|p| p == [0xe6, 0xe6, 0xe6, 0]));
        assert!(wet[54..].chunks_exact(4).all(|p| p == [0xe8, 0xc6, 0xaa, 0]));
        // (rows from the bottom up: tile 1, 1 is the upper right quarter)
        let at = |x: usize, y: usize| &whole[54 + (y * 256 + x) * 4..][..4];
        assert_eq!(whole.len(), 54 + 256 * 256 * 4);
        assert_eq!((at(10, 10), at(200, 200), at(10, 200)), (&[0xe6, 0xe6, 0xe6, 0][..], &[0xe8, 0xc6, 0xaa, 0][..], &[0xe6, 0xe6, 0xe6, 0][..]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Against OMSI's own pictures: `OPENMAPPER_ROADMAP_MAP` is a map folder of the
    /// installation; the pictures go to the temporary folder, and the map is only read.
    #[test]
    #[ignore = "needs a map with OMSI's own roadmap"]
    fn a_roadmap_is_the_one_omsi_made() {
        let map = PathBuf::from(std::env::var("OPENMAPPER_ROADMAP_MAP").expect("OPENMAPPER_ROADMAP_MAP"));
        let omsi = map.parent().and_then(Path::parent).unwrap().to_path_buf();
        let roots = Roots { omsi: omsi.clone(), content: omsi };
        let mut doc = Document::load_in_place(&roots, &map.join("global.cfg")).unwrap();
        let theirs = folder(&map);
        let out = std::env::temp_dir().join(format!("openmapper-roadmap-real-{}", std::process::id()));
        doc.dir = out.clone();
        Order::new(&doc, &roots).run(&AtomicUsize::new(0)).unwrap();
        let (mut same, mut other) = (0, Vec::new());
        for k in doc.tiles.keys() {
            let f = format!("tile_{}_{}.map.roadmap.bmp", k.0, k.1);
            let Ok(want) = std::fs::read(theirs.join(&f)) else { continue };
            if want == std::fs::read(folder(&out).join(&f)).unwrap() { same += 1 } else { other.push(*k) }
        }
        let whole = std::fs::read(theirs.join("whole.roadmap.bmp")).ok().map(|w| w == std::fs::read(folder(&out).join("whole.roadmap.bmp")).unwrap());
        std::fs::remove_dir_all(&out).unwrap();
        println!("identical {same}, other {}: {:?}; whole identical: {whole:?}", other.len(), &other[..other.len().min(12)]);
    }
}
