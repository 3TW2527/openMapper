//! The road map pictures of OMSI 2 (its editor's "Create Roadmap"): one picture of each tile,
//! `texture\map\<tile>.map.roadmap.bmp` (256 × 256), and the whole map in one,
//! `texture\map\whole.roadmap.bmp` (128 pixels a tile).
//!
//! They are to be the same as the original's to the pixel, so everything is done as Omsi.exe
//! does it (`CreateRoadMap`), in its order and with its rounding, and drawn by the same Windows
//! calls (GDI): the ground, trees as circles, water where it stands over the ground, then
//! three rounds over the paths - grey edges and pavements, white carriageways, dark rails.
//! What lies on the eight tiles around is drawn too, for what reaches over the edge.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec2, Mat4, Vec2, Vec3};
use omsi_map::{Terrain, Tile};
use omsi_scenery::PathDef;
use omsi_world::map_index::{self, MapIndex, Pose};

/// Pixels along a tile's edge: in its own picture, and in the one of the whole map.
pub const SINGLE: i32 = 256;
pub const WHOLE: i32 = 128;

const GROUND: u32 = 0xE6E6E6;
const TREE: u32 = 0x67BC89;
const WATER: u32 = 0xAAC6E8;
const ROUNDS: [u32; 3] = [0xB4B4B4, 0xFFFFFF, 0x808080];

/// What the pictures need of an object's file.
#[derive(Default, Clone)]
pub struct ObjectInfo {
    pub paths: Vec<PathDef>,
    /// Height and width ratio of a `[tree]` whose map entry gives none.
    pub tree: Option<(f32, f32)>,
    pub attachments: Vec<Mat4>,
}

/// One path: a line of points in its tile's metres (x east, y north).
struct Path {
    kind: i32,
    pts: Vec<Vec2>,
}

/// What one tile brings into the pictures.
#[derive(Default)]
pub struct Parts {
    paths: Vec<Path>,
    /// Foot and width of each tree.
    trees: Vec<(Vec2, f32)>,
}

pub struct Ground<'a> {
    pub terrain: &'a Terrain,
    pub water: Option<[f32; 4]>,
}

// From here on the sums are the game's own, rounding by rounding (they were matched with its
// d3dx9.dll and its pictures): a point that falls on the edge of a pixel goes to the one side or
// the other by its last digit, and takes a whole road's line with it. Direct3D sets the
// processor to single precision, so every step is in f32, and the order of the steps counts.

/// How many pieces a path is drawn in: one for each half degree it turns. (With the
/// original's π of seven digits: whether a bend of 15° has 30 pieces or 31 hangs on it.)
fn pieces(k: f32, length: f32) -> usize {
    const HALF_DEGREE: f64 = 3.141593 / 360.0;
    if k == 0.0 {
        return 1;
    }
    (((k.abs() * length) as f64 / HALF_DEGREE) as f32 as i64 + 1).clamp(0, 100_000) as usize
}

/// What is left of 1 where Direct3D divides by it the quick way.
const ALMOST_ONE: f32 = 0.99999994;

fn sin_cos(a: f32) -> (f32, f32) {
    let (s, c) = (a as f64).sin_cos();
    (s as f32, c as f32)
}

/// Where piece `i` of `n` begins on a path of length `len`.
fn piece(i: usize, n: usize, len: f32) -> f32 {
    i as f32 * len / n as f32
}

/// The point `s` metres along a path turning by `k` (1 / radius), `x` beside its line:
/// (beside, along) in the frame of the path's start.
fn along(k: f32, x: f32, s: f32) -> Vec2 {
    if k == 0.0 {
        return Vec2::new(x, s);
    }
    let r = 1.0 / k;
    let (sin, cos) = sin_cos(s * k);
    let x = x - r;
    Vec2::new(x * cos * ALMOST_ONE + r, -(x * sin) * ALMOST_ONE)
}

/// A turn clockwise, as the quaternion (0, y, 0, w).
#[derive(Clone, Copy)]
struct Turn {
    y: f32,
    w: f32,
}

impl Turn {
    fn radians(deg: f32) -> f32 {
        deg * std::f32::consts::PI / 180.0
    }

    /// As a spline has it, out of its matrix.
    fn of_matrix(deg: f32) -> Turn {
        let (s, c) = sin_cos(Self::radians(deg));
        if c + 1.0 + c > 0.0 {
            let q = 2.0 * (c + 1.0 + c + 1.0).sqrt();
            Turn { y: (s + s) / q, w: 0.25 * q }
        } else {
            let q = 2.0 * (1.0 - c - c + 1.0).sqrt();
            Turn { y: 0.25 * q, w: (s + s) / q }
        }
    }

    /// As an object and a path in it have it.
    fn of_angle(deg: f32) -> Turn {
        let (y, w) = sin_cos(Self::radians(deg) * 0.5);
        Turn { y, w }
    }

    fn then(self, o: Turn) -> Turn {
        Turn { y: self.y * o.w + self.w * o.y, w: self.w * o.w - self.y * o.y }
    }

    fn apply(self, p: Vec2) -> Vec2 {
        let (cos, sin) = (1.0 - 2.0 * (self.y * self.y), 2.0 * (self.y * self.w));
        Vec2::new(p.x * cos + p.y * sin, -p.x * sin + p.y * cos) * ALMOST_ONE
    }
}

fn curvature(radius: f32) -> f32 {
    if radius == 0.0 { 0.0 } else { 1.0 / radius }
}

impl Parts {
    /// The paths and trees of a tile as its file has them (heights do not matter here, only how
    /// far an object leans).
    pub fn of_tile(t: &Tile, index: &MapIndex, spline: &mut dyn FnMut(&str) -> Option<Vec<PathDef>>, object: &mut dyn FnMut(&str) -> Option<Arc<ObjectInfo>>) -> Parts {
        let mut out = Parts::default();
        for s in t.splines.iter().filter(|s| !s.deleted) {
            let Some(paths) = spline(&s.file) else { continue };
            let (k, len) = (curvature(s.radius as f32), s.length as f32);
            let at = Vec2::new(s.pos[0] as f32, s.pos[1] as f32);
            let n = pieces(k, len);
            let turn = Turn::of_matrix(s.heading as f32);
            for p in &paths {
                let x = if s.mirror { -p.start[0] } else { p.start[0] };
                let pts = (0..=n).map(|i| turn.apply(along(k, x, piece(i, n, len))) + at).collect();
                out.paths.push(Path { kind: p.kind, pts });
            }
        }
        // the objects themselves, those of the rows along the splines, and what hangs on them
        let mut poses: HashMap<i64, (Pose, Arc<ObjectInfo>)> = HashMap::new();
        for o in &t.objects {
            let Some(info) = object(&o.file) else { continue };
            let rot = omsi_geometry::object_rotation(omsi_geometry::map_rotation(o.rot));
            let pose = Pose { pos: glam::DVec3::new(o.pos[0], o.pos[1], 0.0), rot };
            out.object(&info, &pose, &o.extra);
            poses.insert(o.id, (pose, info));
        }
        for a in &t.spline_attachments {
            let Some(info) = object(&a.file) else { continue };
            if a.repeater.is_none() && map_index::row_starts_before_its_spline(a, &t.splines) {
                continue;
            }
            let row = map_index::tile_row_objects(a, &t.splines, DVec2::ZERO, Some(index));
            let first = row.iter().map(|(_, o)| o.index).min();
            for (_, o) in &row {
                out.object(&info, &o.pose, &a.strings);
                if a.repeater.is_none() && Some(o.index) == first {
                    poses.entry(a.id).or_insert((o.pose, info.clone()));
                }
            }
        }
        for o in &t.attach_objects {
            let Some(info) = object(&o.file) else { continue };
            let Some((parent, on)) = o.parent_id.and_then(|p| poses.get(&p)) else { continue };
            let point = on.attachments.get(o.attach_index).copied().unwrap_or(Mat4::IDENTITY);
            let pose = parent.attached(&point, omsi_geometry::map_rotation(o.rot));
            out.object(&info, &pose, &o.extra);
            poses.insert(o.id, (pose, info));
        }
        out
    }

    fn object(&mut self, info: &ObjectInfo, pose: &Pose, strings: &[String]) {
        let at = pose.pos.truncate().as_vec2();
        if let Some((h, r)) = info.tree {
            // (texture, height, width ratio)
            let given = strings.first().is_some_and(|s| !s.is_empty()) && strings.len() > 2;
            let num = |i: usize| strings[i].trim().parse::<f32>().unwrap_or(0.0);
            self.trees.push((at, if given { num(1) * num(2) } else { h * r }));
        }
        for p in &info.paths {
            let (k, len) = (curvature(p.end[1]), p.end[2]);
            let n = pieces(k, len);
            let (g0, g1) = (p.params.get(6).copied().unwrap_or(0.0), p.params.get(7).copied().unwrap_or(0.0));
            // (its start is put down first, then what follows is turned with the object)
            let ahead = pose.rot.y_axis;
            if pose.rot.x_axis.z.abs() < 1e-6 && ahead.z.abs() < 1e-6 {
                let turn = Turn::of_angle((ahead.x as f64).atan2(ahead.y as f64).to_degrees() as f32);
                let start = turn.apply(Vec2::new(p.start[0], p.start[1])) + at;
                let turn = Turn::of_angle(p.end[0]).then(turn);
                let pts = (0..=n).map(|i| turn.apply(along(k, 0.0, piece(i, n, len))) + start).collect();
                self.paths.push(Path { kind: p.kind, pts });
                continue;
            }
            let start = at + pose.rot.transform_vector3(Vec3::from(p.start)).truncate();
            let rot = pose.rot * Mat4::from_rotation_z(-p.end[0].to_radians());
            let pts = (0..=n).map(|i| {
                let s = piece(i, n, len);
                let rise = if len == 0.0 { 0.0 } else { g0 * s + (g1 - g0) / (2.0 * len) * s * s };
                let v = along(k, 0.0, s);
                start + rot.transform_vector3(v.extend(rise)).truncate()
            }).collect();
            self.paths.push(Path { kind: p.kind, pts });
        }
    }
}

/// The height over a cell's four corners, on the two triangles OMSI cuts it into.
fn on_cell(h: [f32; 4], u: f32, v: f32) -> f32 {
    let [h00, h10, h01, h11] = h;
    if v < u { h00 + (h10 - h00) * u + (h11 - h10) * v } else { h00 + (h11 - h01) * u + (h01 - h00) * v }
}

impl Ground<'_> {
    /// Whether water stands over the ground at a place given in parts of the tile's edge.
    fn wet(&self, u: f32, v: f32) -> bool {
        let Some(w) = self.water else { return false };
        self.depth(u, v) > -on_cell(w, u, v)
    }

    /// How far the ground lies below 0, as a ray from a kilometre up finds it. (From there a
    /// height is only good to a twentieth of a millimetre, and flat shores lie just there.)
    fn depth(&self, u: f32, v: f32) -> f32 {
        const UP: f32 = 1000.0;
        let ts = omsi_map::tile_size() as f32;
        let cells = self.terrain.cells;
        let cell = |t: f32| ((t * cells as f32) as usize).min(cells - 1);
        let (i, j) = (cell(u), cell(v));
        let corner = |a: usize, b: usize| {
            let edge = |n: usize| (n as f64 * ts as f64 / cells as f64) as f32;
            Vec3::new(edge(i + a), self.terrain.height_at(i + a, j + b), edge(j + b))
        };
        let below = v * cells as f32 - (j as f32) < u * cells as f32 - i as f32;
        let (a, b, c) = (corner(0, 0), if below { corner(1, 1) } else { corner(0, 1) }, if below { corner(1, 0) } else { corner(1, 1) });
        let dot = |a: Vec3, b: Vec3| a.y * b.y + a.z * b.z + a.x * b.x;
        let (e1, e2) = (b - a, c - a);
        // (straight down × e2)
        let p = Vec3::new(-e2.z, 0.0, e2.x);
        let det = dot(e1, p);
        let from = (Vec3::new(u * ts, UP, v * ts) - a) * det.signum();
        dot(e2, from.cross(e1)) / det.abs() - UP
    }
}

/// Whole pixels as OMSI cuts them off (towards 0, so nothing is lost beyond the edge).
fn pixel(p: Vec2, size: i32) -> (i32, i32) {
    let ts = omsi_map::tile_size() as f32;
    ((p.x / ts * size as f32) as i32, ((1.0 - p.y / ts) * size as f32) as i32)
}

/// A length in pixels, halves to the even number.
fn pixels(m: f32, size: i32) -> i32 {
    ((m as f64 / omsi_map::tile_size()) * size as f64).round_ties_even() as i32
}

/// Whether all between two points, and `margin` pixels around it, lies beside the picture.
fn outside(a: (i32, i32), b: (i32, i32), margin: i32, size: i32) -> bool {
    a.0.max(b.0) < -margin || a.1.max(b.1) < -margin || a.0.min(b.0) > size + margin || a.1.min(b.1) > size + margin
}

/// One tile's picture, `size` pixels a side (0xRRGGBB, the north edge first). `around` has the
/// tile itself and its neighbours, each with how many tiles it lies east and north.
pub fn draw_tile(size: i32, ground: &Ground, around: &[((i32, i32), &Parts)]) -> std::io::Result<Vec<u32>> {
    let ts = omsi_map::tile_size() as f32;
    let place = |p: Vec2, (dx, dy): (i32, i32)| pixel(Vec2::new(dx as f32 * ts + p.x, dy as f32 * ts + p.y), size);
    let mut c = gdi::Canvas::new(size, size)?;
    c.fill(GROUND);
    c.brush(TREE);
    for (d, t) in around {
        for (at, width) in &t.trees {
            let (x, y) = place(*at, *d);
            let r = pixels(width / 2.0, size);
            if outside((x, y), (x, y), r + 1, size) {
                continue;
            }
            c.ellipse(x - r, y - r, x + r, y + r);
        }
    }
    if ground.water.is_some() {
        c.pixels(|x, y| ground.wet((x as f32 + 0.5) / size as f32, 1.0 - (y as f32 + 0.5) / size as f32).then_some(WATER));
    }
    for (round, colour) in ROUNDS.into_iter().enumerate() {
        c.brush(colour);
        // (a bend is cut into far more pieces than it has pixels, and what is drawn twice in one
        // round looks no different: only the first is)
        let mut done = std::collections::HashSet::new();
        for (d, t) in around {
            for p in &t.paths {
                let width = match (round, p.kind) {
                    (0, 1) => pixels(3.0, size),
                    (0, 0) => pixels(5.0, size) + 5,
                    (1, 0) => pixels(5.0, size),
                    (2, 2) => pixels(2.0, size),
                    _ => continue,
                };
                c.pen(width, colour);
                let half = width / 2;
                let mut before = None;
                for q in &p.pts {
                    let (x, y) = place(*q, *d);
                    // (most of what the tiles around bring is far off the picture)
                    if let Some(b) = before.filter(|b| !outside(*b, (x, y), width + 2, size) && done.insert((*b, (x, y), width))) {
                        c.line(b, (x, y));
                    }
                    if !outside((x, y), (x, y), width + 2, size) && done.insert(((x, y), (i32::MAX, 0), width)) {
                        c.ellipse(x - half, y - half, x + half, y + half);
                    }
                    before = Some((x, y));
                }
            }
        }
    }
    c.finish()
}

/// The tiles' small pictures laid beside each other, the north-west one first.
pub struct Whole {
    pub width: i32,
    pub height: i32,
    west: i32,
    north: i32,
    pixels: Vec<u32>,
}

impl Whole {
    pub fn new(tiles: impl Iterator<Item = (i32, i32)> + Clone) -> Option<Whole> {
        let (west, east) = (tiles.clone().map(|k| k.0).min()?, tiles.clone().map(|k| k.0).max()?);
        let (south, north) = (tiles.clone().map(|k| k.1).min()?, tiles.map(|k| k.1).max()?);
        // (a stray tile far out must not ask for more memory than there is)
        let width = i32::try_from((east as i64 - west as i64 + 1) * WHOLE as i64).ok()?;
        let height = i32::try_from((north as i64 - south as i64 + 1) * WHOLE as i64).ok()?;
        (width as i64 * height as i64 * 4 < i32::MAX as i64).then(|| Whole { width, height, west, north, pixels: vec![GROUND; width as usize * height as usize] })
    }

    pub fn put(&mut self, (tx, ty): (i32, i32), tile: &[u32]) {
        let (x, y) = (((tx - self.west) * WHOLE) as usize, ((self.north - ty) * WHOLE) as usize);
        for (row, line) in tile.chunks_exact(WHOLE as usize).enumerate() {
            let at = (y + row) * self.width as usize + x;
            self.pixels[at..at + line.len()].copy_from_slice(line);
        }
    }

    pub fn to_bmp(&self) -> Vec<u8> {
        bmp(self.width, self.height, &self.pixels)
    }
}

/// A picture as the file OMSI writes: 32 bits a pixel, the bottom row first.
pub fn bmp(width: i32, height: i32, pixels: &[u32]) -> Vec<u8> {
    let bytes = pixels.len() as u32 * 4;
    let mut out = Vec::with_capacity(54 + bytes as usize);
    out.extend_from_slice(b"BM");
    for v in [54 + bytes, 0, 54, 40, width as u32, height as u32, 1 | 32 << 16, 0, bytes, 0, 0, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for row in pixels.chunks_exact(width as usize).rev() {
        out.extend(row.iter().flat_map(|p| p.to_le_bytes()));
    }
    out
}

/// Whether the pictures can be made here (they are drawn by Windows).
pub const AVAILABLE: bool = cfg!(windows);

#[cfg(windows)]
mod gdi {
    use std::io::{Error, Result};

    use windows_sys::Win32::Graphics::Gdi::*;

    /// A picture in memory that Windows draws on, as Delphi's canvas has it.
    pub struct Canvas {
        dc: HDC,
        bitmap: HBITMAP,
        bits: *mut u32,
        width: i32,
        height: i32,
        /// What was selected before (put back before the DC goes).
        before: [HGDIOBJ; 3],
        no_pen: HGDIOBJ,
        brush: HGDIOBJ,
        pen: HGDIOBJ,
        pen_is: Option<(i32, u32)>,
    }

    fn colour(rgb: u32) -> u32 {
        (rgb & 0xFF) << 16 | rgb & 0xFF00 | rgb >> 16 & 0xFF
    }

    impl Canvas {
        pub fn new(width: i32, height: i32) -> Result<Canvas> {
            // SAFETY: plain GDI calls; every handle made is checked and freed in `drop`.
            unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                if dc.is_null() {
                    return Err(Error::other("CreateCompatibleDC"));
                }
                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..std::mem::zeroed() };
                let mut bits = std::ptr::null_mut();
                let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
                if bitmap.is_null() || bits.is_null() {
                    DeleteDC(dc);
                    return Err(Error::other("CreateDIBSection"));
                }
                let no_pen = GetStockObject(NULL_PEN);
                let before = [SelectObject(dc, bitmap), SelectObject(dc, no_pen), SelectObject(dc, GetStockObject(WHITE_BRUSH))];
                Ok(Canvas { dc, bitmap, bits: bits.cast(), width, height, before, no_pen, brush: std::ptr::null_mut(), pen: std::ptr::null_mut(), pen_is: None })
            }
        }

        fn as_slice(&mut self) -> &mut [u32] {
            // SAFETY: the section holds width × height pixels of 32 bits while the bitmap lives;
            // GdiFlush ends what GDI still has to draw on it.
            unsafe {
                GdiFlush();
                std::slice::from_raw_parts_mut(self.bits, self.width as usize * self.height as usize)
            }
        }

        pub fn fill(&mut self, rgb: u32) {
            self.as_slice().fill(rgb);
        }

        /// Every pixel `f` has a colour for is set to it.
        pub fn pixels(&mut self, f: impl Fn(i32, i32) -> Option<u32>) {
            let w = self.width;
            for (i, p) in self.as_slice().iter_mut().enumerate() {
                if let Some(c) = f(i as i32 % w, i as i32 / w) {
                    *p = c;
                }
            }
        }

        pub fn brush(&mut self, rgb: u32) {
            // SAFETY: the old brush is deleted only once the new one is selected.
            unsafe {
                let b = CreateSolidBrush(colour(rgb));
                SelectObject(self.dc, b);
                if !self.brush.is_null() {
                    DeleteObject(self.brush);
                }
                self.brush = b;
            }
        }

        pub fn pen(&mut self, width: i32, rgb: u32) {
            if self.pen_is == Some((width, rgb)) {
                return;
            }
            // SAFETY: the pen is only selected while a line is drawn, so the old one is free.
            unsafe {
                if !self.pen.is_null() {
                    DeleteObject(self.pen);
                }
                self.pen = CreatePen(PS_SOLID, width, colour(rgb));
            }
            self.pen_is = Some((width, rgb));
        }

        pub fn line(&mut self, a: (i32, i32), b: (i32, i32)) {
            // SAFETY: a valid DC and pen.
            unsafe {
                SelectObject(self.dc, self.pen);
                MoveToEx(self.dc, a.0, a.1, std::ptr::null_mut());
                LineTo(self.dc, b.0, b.1);
                SelectObject(self.dc, self.no_pen);
            }
        }

        /// Filled, without an outline.
        pub fn ellipse(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
            // SAFETY: a valid DC.
            unsafe { Ellipse(self.dc, x0, y0, x1, y1) };
        }

        pub fn finish(mut self) -> Result<Vec<u32>> {
            Ok(self.as_slice().iter().map(|p| p & 0xFF_FFFF).collect())
        }
    }

    impl Drop for Canvas {
        fn drop(&mut self) {
            // SAFETY: what was selected before is put back, then each handle is freed once.
            unsafe {
                for o in self.before {
                    SelectObject(self.dc, o);
                }
                for o in [self.brush, self.pen, self.bitmap] {
                    if !o.is_null() {
                        DeleteObject(o);
                    }
                }
                DeleteDC(self.dc);
            }
        }
    }
}

#[cfg(not(windows))]
mod gdi {
    use std::io::{Error, ErrorKind, Result};

    /// The pictures are Windows' own drawing: there is none of it here.
    pub struct Canvas;

    impl Canvas {
        pub fn new(_: i32, _: i32) -> Result<Canvas> {
            Err(Error::new(ErrorKind::Unsupported, "Windows only"))
        }
        pub fn fill(&mut self, _: u32) {}
        pub fn pixels(&mut self, _: impl Fn(i32, i32) -> Option<u32>) {}
        pub fn brush(&mut self, _: u32) {}
        pub fn pen(&mut self, _: i32, _: u32) {}
        pub fn line(&mut self, _: (i32, i32), _: (i32, i32)) {}
        pub fn ellipse(&mut self, _: i32, _: i32, _: i32, _: i32) {}
        pub fn finish(self) -> Result<Vec<u32>> {
            Err(Error::new(ErrorKind::Unsupported, "Windows only"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bend of 15° has 30 pieces and one of 90° has 180, by the original's own π.
    #[test]
    fn a_bend_has_a_piece_for_each_half_degree() {
        let turned = |deg: f32| pieces(1.0 / 50.0, 50.0 * deg.to_radians());
        assert_eq!((pieces(0.0, 80.0), turned(15.0), turned(90.0)), (1, 30, 180));
    }

    /// A point of Cherryland V6 (tile -2, -25) that lies on the edge between two pixels: OMSI's
    /// picture has it in the right hand one, and it only gets there with the original's rounding.
    #[test]
    fn a_point_on_the_edge_of_a_pixel_falls_where_omsi_has_it() {
        let (k, len) = (curvature(-99.9999984306749f64 as f32), 35.0000011687231f64 as f32);
        assert_eq!(pieces(k, len), 41);
        let at = Vec2::new(99.230608297191f64 as f32, 65.2365881124323f64 as f32);
        let p = Turn::of_matrix(539.965693634806f64 as f32).apply(along(k, 2.0, piece(3, 41, len))) + at;
        assert_eq!(pixel(p, SINGLE), (83, 202));
    }
}
