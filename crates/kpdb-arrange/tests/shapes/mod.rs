//! Synthetic Projects (nested, flat, hub-heavy) and the acceptance metrics.
#![allow(dead_code)]

use kpdb_arrange::*;

/// SplitMix64, by hand, so the shapes are the same everywhere.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    /// Percent chance.
    pub fn chance(&mut self, pct: u64) -> bool {
        self.next() % 100 < pct
    }
}

pub struct Shape {
    pub input: Input,
    /// Tables only.
    pub tables: Vec<usize>,
}

fn group(input: &mut Input, name: &str, parent: Option<usize>) -> usize {
    input.nodes.push(Node {
        id: name.into(),
        parent,
        kind: Kind::Group { collapsed: false },
        existing: None,
    });
    input.nodes.len() - 1
}

fn table(input: &mut Input, shape_tables: &mut Vec<usize>, parent: Option<usize>, r: &mut Rng) {
    let fields = 4 + r.below(11) as i64;
    let h = 32 + 24 * fields + 8;
    input.nodes.push(Node {
        id: format!("t{}", input.nodes.len()),
        parent,
        kind: Kind::Leaf { w: 192, h },
        existing: None,
    });
    shape_tables.push(input.nodes.len() - 1);
}

pub fn nested(seed: u64, target: usize, tops: usize) -> Shape {
    let mut r = Rng(seed);
    let mut s = Shape {
        input: Input::default(),
        tables: vec![],
    };
    let mut leaves = vec![];
    for ti in 0..tops {
        let t = group(&mut s.input, &format!("top{ti}"), None);
        for si in 0..(3 + r.below(3)) {
            let sg = group(&mut s.input, &format!("sub{ti}_{si}"), Some(t));
            if r.chance(60) {
                for li in 0..(2 + r.below(3)) {
                    leaves.push(group(
                        &mut s.input,
                        &format!("leaf{ti}_{si}_{li}"),
                        Some(sg),
                    ));
                }
            } else {
                leaves.push(sg);
            }
        }
    }
    let per = target / leaves.len();
    let mut made = 0;
    for (i, &g) in leaves.iter().enumerate() {
        let n = if i == leaves.len() - 1 {
            target - made
        } else {
            (per * (60 + r.below(80)) / 100).max(1).min(target - made)
        };
        for _ in 0..n {
            table(&mut s.input, &mut s.tables, Some(g), &mut r);
        }
        made += n;
    }
    // Links mostly inside a Group, some across.
    let tables = s.tables.clone();
    let mut by_parent: std::collections::BTreeMap<Option<usize>, Vec<usize>> = Default::default();
    for &t in &tables {
        by_parent
            .entry(s.input.nodes[t].parent)
            .or_default()
            .push(t);
    }
    for &t in &tables {
        let k = if r.chance(30) { 0 } else { 1 + r.below(2) };
        for _ in 0..k {
            let pool = &by_parent[&s.input.nodes[t].parent];
            // 80% inside the Group, 20% in a neighbouring Group (same
            // grandparent), like real schemas.
            let o = if r.chance(80) {
                pool[r.below(pool.len())]
            } else {
                let gp = s.input.nodes[t]
                    .parent
                    .and_then(|g| s.input.nodes[g].parent);
                let near: Vec<usize> = tables
                    .iter()
                    .copied()
                    .filter(|&o| {
                        let og = s.input.nodes[o].parent;
                        og.and_then(|g| s.input.nodes[g].parent) == gp
                    })
                    .collect();
                near[r.below(near.len())]
            };
            if o != t {
                s.input.links.push(Link {
                    a: t,
                    b: o,
                    weight: 1,
                });
            }
        }
    }
    s
}

pub fn flat(seed: u64, n: usize) -> Shape {
    let mut r = Rng(seed);
    let mut s = Shape {
        input: Input::default(),
        tables: vec![],
    };
    for _ in 0..n {
        table(&mut s.input, &mut s.tables, None, &mut r);
    }
    for t in 0..n {
        let k = if r.chance(30) { 0 } else { 1 + r.below(2) };
        for _ in 0..k {
            let o = if r.chance(80) {
                ((t / 35) * 35 + r.below(35)).min(n - 1)
            } else {
                r.below(n)
            };
            if o != t {
                s.input.links.push(Link {
                    a: t,
                    b: o,
                    weight: 1,
                });
            }
        }
    }
    s
}

/// Nested, but 80% of the Tables link to one of 15 hubs.
pub fn hubby(seed: u64, target: usize, tops: usize) -> Shape {
    let mut s = nested(seed, target, tops);
    let mut r = Rng(seed ^ 0xABCDEF);
    s.input.links.clear();
    let tables = s.tables.clone();
    let hubs: Vec<usize> = (0..15).map(|_| tables[r.below(tables.len())]).collect();
    for &t in &tables {
        if r.chance(80) {
            let h = hubs[r.below(hubs.len())];
            if h != t {
                s.input.links.push(Link {
                    a: t,
                    b: h,
                    weight: 1,
                });
            }
        }
        if r.chance(30) {
            let sib: Vec<usize> = tables
                .iter()
                .copied()
                .filter(|&o| s.input.nodes[o].parent == s.input.nodes[t].parent)
                .collect();
            let o = sib[r.below(sib.len())];
            if o != t {
                s.input.links.push(Link {
                    a: t,
                    b: o,
                    weight: 1,
                });
            }
        }
    }
    s
}

// ------------------------------------------------------------ metrics

#[derive(Clone, Copy, Debug)]
pub struct R {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

/// Absolute drawn boxes of every placed node, and of the arranged root.
pub fn absolute(input: &Input, a: &Arrangement) -> Vec<Option<R>> {
    let n = input.nodes.len();
    let mut anchor: Vec<Option<(i64, i64)>> = vec![None; n];
    let mut out = vec![None; n];
    // parents come before children only by construction order in these
    // shapes; iterate until stable to be safe
    for _ in 0..8 {
        for i in 0..n {
            let Some(p) = a.placements[i] else { continue };
            let base = match input.nodes[i].parent {
                None => Some((0, 0)),
                Some(g) if Some(g) == input.root => Some((0, 0)),
                Some(g) => anchor[g],
            };
            if let Some(b) = base {
                let ax = b.0 + p.x;
                let ay = b.1 + p.y;
                anchor[i] = Some((ax, ay));
                out[i] = Some(R {
                    x: ax + p.ox,
                    y: ay + p.oy,
                    w: p.w,
                    h: p.h,
                });
            }
        }
    }
    out
}

fn overlaps(a: R, b: R) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// (overlapping pairs among siblings, children outside their Group's box)
pub fn overlap_and_containment(input: &Input, a: &Arrangement) -> (usize, usize) {
    let rects = absolute(input, a);
    let mut by_parent: std::collections::BTreeMap<Option<usize>, Vec<usize>> = Default::default();
    for (i, r) in rects.iter().enumerate() {
        if r.is_some() {
            by_parent.entry(input.nodes[i].parent).or_default().push(i);
        }
    }
    let (mut ov, mut outside) = (0, 0);
    for (parent, kids) in &by_parent {
        let boxr = parent.and_then(|g| rects[g]);
        for (k, &i) in kids.iter().enumerate() {
            let ri = rects[i].unwrap();
            if let Some(b) = boxr {
                if ri.x < b.x || ri.y < b.y || ri.x + ri.w > b.x + b.w || ri.y + ri.h > b.y + b.h {
                    outside += 1;
                }
            }
            for &j in &kids[k + 1..] {
                if overlaps(ri, rects[j].unwrap()) {
                    ov += 1;
                }
            }
        }
    }
    (ov, outside)
}

/// Area of the whole arrangement (bounding box of the top-level boxes).
pub fn total_area(input: &Input, a: &Arrangement) -> i64 {
    if let Some(r) = a.root {
        return r.w * r.h;
    }
    let rects = absolute(input, a);
    let (mut x1, mut y1, mut x2, mut y2) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for (i, r) in rects.iter().enumerate() {
        if input.nodes[i].parent.is_none() {
            if let Some(r) = r {
                x1 = x1.min(r.x);
                y1 = y1.min(r.y);
                x2 = x2.max(r.x + r.w);
                y2 = y2.max(r.y + r.h);
            }
        }
    }
    (x2 - x1) * (y2 - y1)
}

/// Sum of centre-to-centre distances of all links.
pub fn link_length(input: &Input, a: &Arrangement) -> f64 {
    let rects = absolute(input, a);
    input
        .links
        .iter()
        .filter_map(|l| {
            let (p, q) = (rects[l.a]?, rects[l.b]?);
            let dx = (p.x + p.w / 2 - q.x - q.w / 2) as f64;
            let dy = (p.y + p.h / 2 - q.y - q.h / 2) as f64;
            Some((dx * dx + dy * dy).sqrt())
        })
        .sum()
}

/// FNV-1a over every placement, for byte-identity checks.
pub fn digest(a: &Arrangement) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    let mut feed = |v: i64| {
        for b in v.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
    };
    for p in &a.placements {
        match p {
            Some(p) => {
                for v in [p.x, p.y, p.w, p.h, p.ox, p.oy] {
                    feed(v);
                }
            }
            None => feed(i64::MIN),
        }
    }
    h
}
