//! A compact binary encoding of a [`Scene`] (ADR 0010 measures it against
//! JSON). Little-endian throughout:
//!
//! ```text
//! u32 magic "KPS1"
//! u32 string_blob_utf16_len, u32 string_count, then string_count u32
//!     end offsets (in UTF-16 code units, so JavaScript can slice one decoded
//!     blob instead of decoding thousands of small strings), then the blob
//!     as UTF-8: u32 byte length + bytes
//! i32 layout (string index, -1 none), u32 label_color
//! u32 node_count, then per node 18 x i32:
//!     id kind parent(-1) label x y w h anchor_x anchor_y rel_x rel_y
//!     collapsed(0/1) table_count(-1) group_count(-1) object_count(-1) fill(-1)
//!     preview_count, followed by that many string indices
//! u32 hidden_count, per item 3 x u32 (id kind label)
//! u32 link_count, per link 3 x u32 (from to kind)
//! ```
//!
//! Coordinates are the integers the Layout works in; they are stored as
//! `i32` and saturate beyond that (a canvas that wide is already broken).

use std::collections::HashMap;

use crate::dto::Scene;

const MAGIC: &[u8; 4] = b"KPS1";

#[derive(Default)]
struct Strings {
    index: HashMap<String, u32>,
    list: Vec<String>,
}

impl Strings {
    fn id(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.index.get(s) {
            return i;
        }
        let i = self.list.len() as u32;
        self.index.insert(s.to_string(), i);
        self.list.push(s.to_string());
        i
    }
    fn opt(&mut self, s: Option<&str>) -> i32 {
        s.map_or(-1, |s| self.id(s) as i32)
    }
}

fn int(v: f64) -> i32 {
    v.clamp(i32::MIN as f64, i32::MAX as f64) as i32
}

fn count(v: Option<u32>) -> i32 {
    v.map_or(-1, |v| v as i32)
}

/// The scene as bytes; see the module docs for the layout.
pub fn encode(scene: &Scene) -> Vec<u8> {
    let mut st = Strings::default();
    let mut body: Vec<u8> = Vec::with_capacity(scene.nodes.len() * 80 + scene.links.len() * 12);
    let put = |b: &mut Vec<u8>, v: i32| b.extend_from_slice(&v.to_le_bytes());
    let layout = st.opt(scene.layout.as_deref());
    let label_color = st.id(&scene.label_color);
    put(&mut body, layout);
    put(&mut body, label_color as i32);
    put(&mut body, scene.nodes.len() as i32);
    for n in &scene.nodes {
        let id = st.id(&n.id) as i32;
        let kind = st.id(&n.kind) as i32;
        let parent = st.opt(n.parent.as_deref());
        let label = st.id(&n.label) as i32;
        let fill = st.opt(n.fill.as_deref());
        for v in [id, kind, parent, label] {
            put(&mut body, v);
        }
        for v in [n.x, n.y, n.w, n.h, n.anchor_x, n.anchor_y, n.rel_x, n.rel_y] {
            put(&mut body, int(v));
        }
        put(&mut body, n.collapsed as i32);
        put(&mut body, count(n.table_count));
        put(&mut body, count(n.group_count));
        put(&mut body, count(n.object_count));
        put(&mut body, fill);
        put(&mut body, n.preview.len() as i32);
        for p in &n.preview {
            let i = st.id(p) as i32;
            put(&mut body, i);
        }
    }
    put(&mut body, scene.hidden.len() as i32);
    for h in &scene.hidden {
        for s in [&h.id, &h.kind, &h.label] {
            let i = st.id(s) as i32;
            put(&mut body, i);
        }
    }
    put(&mut body, scene.links.len() as i32);
    for l in &scene.links {
        for s in [&l.from, &l.to, &l.kind] {
            let i = st.id(s) as i32;
            put(&mut body, i);
        }
    }
    let mut blob = String::new();
    let mut ends = Vec::with_capacity(st.list.len());
    let mut units = 0u32;
    for s in &st.list {
        blob.push_str(s);
        units += s.encode_utf16().count() as u32;
        ends.push(units);
    }
    let mut out = Vec::with_capacity(body.len() + blob.len() + ends.len() * 4 + 24);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&units.to_le_bytes());
    out.extend_from_slice(&(ends.len() as u32).to_le_bytes());
    for e in ends {
        out.extend_from_slice(&e.to_le_bytes());
    }
    out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
    out.extend_from_slice(blob.as_bytes());
    out.extend_from_slice(&body);
    out
}
