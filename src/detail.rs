//! The priority of an object on the map: the first number of its record, set by OMSI 2's
//! editor in its Prior. tab. 0 (minimal) is always drawn, 1 (standard) and 2 (full) only from
//! that "object complexity" in the game's options on. omsi-map passes the number over, so it is read
//! from the tile's text beside it, kept by IDCode, and put back into the text a save writes.

use std::collections::BTreeMap;

use crate::doc::{Document, TileKey};
use crate::history::History;

/// The priorities of a tile that are not 0, by IDCode.
pub type Details = BTreeMap<i64, u8>;

/// How far below its keyword a record has its IDCode (the priority is the line below it).
fn id_line(keyword: &str) -> Option<usize> {
    let k = keyword.trim();
    [("[object]", 3), ("[attachobj]", 3), ("[splineattachement]", 3), ("[splineattachement_repeater]", 5)].into_iter().find(|(name, _)| k.eq_ignore_ascii_case(name)).map(|(_, n)| n)
}

/// The priorities in a tile file. A tile older than version 9 has none.
pub fn read(text: &str) -> Details {
    let lines: Vec<&str> = text.lines().collect();
    let at = |i: usize| lines.get(i).map(|l| l.trim()).unwrap_or("");
    let version = lines.iter().position(|l| l.trim().eq_ignore_ascii_case("[version]")).and_then(|i| at(i + 1).parse::<i32>().ok());
    let mut out = Details::new();
    if version.is_none_or(|v| v < 9) {
        return out;
    }
    for i in 0..lines.len() {
        let Some(n) = id_line(lines[i]) else { continue };
        if let (Ok(p @ 1..), Ok(id)) = (at(i + 1).parse::<u8>(), at(i + n).parse::<i64>()) {
            out.insert(id, p);
        }
    }
    out
}

/// `text`, a tile as `tile_text` writes it, with its objects' priorities.
pub fn put(text: String, details: &Details) -> String {
    if details.is_empty() {
        return text;
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let mut change: BTreeMap<usize, u8> = BTreeMap::new();
    for i in 0..lines.len() {
        let Some(n) = id_line(lines[i]) else { continue };
        if let Some(p) = lines.get(i + n).and_then(|l| l.trim().parse::<i64>().ok()).and_then(|id| details.get(&id)) {
            change.insert(i + 1, *p);
        }
    }
    let mut out = String::with_capacity(text.len());
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        match change.get(&i) {
            Some(p) => out.push_str(&p.to_string()),
            None => out.push_str(l),
        }
    }
    out
}

/// Both sides' priorities: mine, but theirs where only they changed one.
pub fn merged(base: &Details, mine: &Details, theirs: &Details) -> Details {
    let mut out = mine.clone();
    for id in base.keys().chain(theirs.keys()) {
        if theirs.get(id) != base.get(id) && mine.get(id) == base.get(id) {
            match theirs.get(id) {
                Some(p) => out.insert(*id, *p),
                None => out.remove(id),
            };
        }
    }
    out
}

/// Those of the whole map (an object may have been moved to another tile since its own was
/// read).
pub fn of_map(doc: &Document) -> Details {
    doc.tiles.values().flat_map(|t| t.detail.iter().map(|(id, p)| (*id, *p))).collect()
}

pub fn of(doc: &Document, id: i64) -> u8 {
    doc.tiles.values().find_map(|t| t.detail.get(&id)).copied().unwrap_or(0)
}

/// Give the objects `(tile, IDCode)` the priority `p`, within the open step.
pub fn set(doc: &mut Document, hist: &mut History, ids: &[(TileKey, i64)], p: u8) {
    for (k, id) in ids {
        let had: Vec<TileKey> = doc.tiles.iter().filter(|(o, t)| *o != k && t.detail.contains_key(id)).map(|(o, _)| *o).collect();
        for o in had.into_iter().chain([*k]) {
            hist.touch_tile(doc, o);
            if let Some(t) = doc.tiles.get_mut(&o) {
                t.detail.remove(id);
                if o == *k && p > 0 {
                    t.detail.insert(*id, p);
                }
                t.touch_content();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::tests::{add_object, flat_map};

    #[test]
    fn a_saved_tile_keeps_its_priorities() {
        let mut doc = flat_map(1);
        add_object(&mut doc, (0, 0), 7, 10.0, 10.0);
        add_object(&mut doc, (0, 0), 8, 20.0, 10.0);
        doc.tiles.get_mut(&(0, 0)).unwrap().tile.spline_attachments.push(omsi_map::SplineAttachment { file: "a.sco".into(), id: 9, repeater: Some((3, 4)), ..Default::default() });
        let mut h = History::default();
        h.begin("x");
        set(&mut doc, &mut h, &[((0, 0), 8), ((0, 0), 9)], 2);
        h.commit();
        let t = &doc.tiles[&(0, 0)];
        let text = put(crate::doc::tile_text(&t.tile), &t.detail);
        assert_eq!(read(&text), Details::from([(8, 2), (9, 2)]));
        // (and nothing else of the file is another)
        assert_eq!(put(text.clone(), &Details::from([(8, 0), (9, 0)])), crate::doc::tile_text(&t.tile));
        assert_eq!(omsi_map::Tile::parse(&omsi_cfg::CfgFile::from_str("t.map", &text)).objects.len(), 2);
        h.undo(&mut doc);
        assert_eq!(of(&doc, 8), 0);
    }
}
