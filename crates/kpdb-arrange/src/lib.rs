//! Auto-arrange: a bottom-up, relationship-aware, force-directed layout over
//! a plain data model (ADR 0007). Pure integer maths, no dependencies, so the
//! output is byte-identical on every platform.
//!
//! Each Group is a flat problem over its children (Tables and already
//! arranged sub-Groups). Links between nodes in different Groups are lifted
//! to the Group where their ends first part ways.

mod force;
mod pack;
mod refine;

use std::collections::BTreeMap;

/// What a node is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A Group; its box is derived from its children. A collapsed Group is
    /// drawn as a fixed tile.
    Group { collapsed: bool },
    /// A Table or other Object with a known size.
    Leaf { w: i64, h: i64 },
}

#[derive(Debug, Clone)]
pub struct Node {
    pub id: String,
    /// Index of the parent Group; `None` is the Project root.
    pub parent: Option<usize>,
    pub kind: Kind,
    /// An existing position (anchor relative to the parent) for
    /// keep-existing mode.
    pub existing: Option<(i64, i64)>,
}

/// A weighted relationship between two nodes (a foreign key, a view
/// dependency, a trigger).
#[derive(Debug, Clone, Copy)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    pub weight: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Input {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    /// The Group to arrange (`None`: the whole Project).
    pub root: Option<usize>,
    /// Keep nodes that have an `existing` position where they are and place
    /// only the others.
    pub keep_existing: bool,
}

/// Where a node goes: `x` and `y` are its anchor relative to the parent's
/// anchor; its drawn box is `w` by `h` at the anchor plus (`ox`, `oy`)
/// (non-zero only for Groups arranged around kept children).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    pub ox: i64,
    pub oy: i64,
    /// False for a kept node, which stays where it was.
    pub placed: bool,
}

#[derive(Debug, Clone)]
pub struct Arrangement {
    /// One per input node; `None` outside the arranged subtree and for the
    /// arranged root Group itself (see `root`).
    pub placements: Vec<Option<Placement>>,
    /// Size of the arranged root Group's box (`x` and `y` are 0); `None`
    /// for the whole Project.
    pub root: Option<Placement>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

/// Sizes in layout units. The defaults match the visualiser's derived sizes.
#[derive(Debug, Clone, Copy)]
pub struct Params {
    pub pad: i64,
    pub header: i64,
    /// Spacing of the plain grid baseline and ideal link spacing.
    pub gap: i64,
    /// Minimum space between neighbours.
    pub margin: i64,
    pub tile_w: i64,
    pub tile_h: i64,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            pad: 24,
            header: 32,
            gap: 32,
            margin: 16,
            tile_w: 192,
            tile_h: 96,
        }
    }
}

/// Progress after each Group has been arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub groups_done: usize,
    pub groups_total: usize,
}

#[derive(Default)]
pub struct Options<'a> {
    pub params: Params,
    /// Polled often; return true to stop with `Cancelled`.
    pub cancel: Option<&'a dyn Fn() -> bool>,
    pub progress: Option<&'a mut dyn FnMut(Progress)>,
}

pub(crate) struct Ctx<'a> {
    pub p: Params,
    cancel: Option<&'a dyn Fn() -> bool>,
}

impl Ctx<'_> {
    pub(crate) fn check(&self) -> Result<(), Cancelled> {
        match self.cancel {
            Some(f) if f() => Err(Cancelled),
            _ => Ok(()),
        }
    }
}

/// Arrange with default parameters and no hooks.
pub fn arrange(input: &Input) -> Result<Arrangement, Cancelled> {
    arrange_with(input, &mut Options::default())
}

pub fn arrange_with(input: &Input, opts: &mut Options) -> Result<Arrangement, Cancelled> {
    solve(input, opts, false)
}

/// The plain grid packing the area check compares with: the same bottom-up
/// composition, but every Group is a row-by-row grid in input order.
pub fn grid_baseline(input: &Input, params: Params) -> Arrangement {
    let mut o = Options {
        params,
        ..Options::default()
    };
    solve(input, &mut o, true).expect("no cancel hook")
}

/// Geometry of a finished Group: its box relative to its anchor.
#[derive(Clone, Copy, Default)]
pub(crate) struct GroupBox {
    pub w: i64,
    pub h: i64,
    pub ox: i64,
    pub oy: i64,
}

fn solve(input: &Input, opts: &mut Options, grid_only: bool) -> Result<Arrangement, Cancelled> {
    let n = input.nodes.len();
    let ctx = Ctx {
        p: opts.params,
        cancel: opts.cancel,
    };
    let p = ctx.p;
    let slot = |parent: Option<usize>| parent.unwrap_or(n);
    let root_slot = slot(input.root);

    // Which nodes are in the arranged subtree, and their depth below it.
    let mut depth: Vec<Option<usize>> = vec![None; n + 1];
    depth[root_slot] = Some(0);
    for i in 0..n {
        let mut chain = vec![i];
        let mut cur = input.nodes[i].parent;
        let mut found = None;
        let mut steps = 0;
        while steps <= n {
            if let Some(d) = depth[slot(cur)] {
                found = Some(d);
                break;
            }
            match cur {
                Some(c) => {
                    chain.push(c);
                    cur = input.nodes[c].parent;
                }
                None => break,
            }
            steps += 1;
        }
        if let Some(mut d) = found {
            for &c in chain.iter().rev() {
                d += 1;
                depth[c] = Some(d);
            }
        }
    }
    let mut kids: Vec<Vec<usize>> = vec![Vec::new(); n + 1];
    let mut index_in_parent = vec![0usize; n];
    for i in 0..n {
        if depth[i].is_some() && Some(i) != input.root {
            let s = slot(input.nodes[i].parent);
            index_in_parent[i] = kids[s].len();
            kids[s].push(i);
        }
    }

    // Lift every link to the Group where its ends first part ways.
    let chain = |mut x: usize| {
        let mut v = vec![x];
        while let Some(par) = input.nodes[x].parent {
            if Some(par) == input.root {
                break;
            }
            v.push(par);
            x = par;
        }
        v.reverse();
        v
    };
    let mut lifted: Vec<BTreeMap<(usize, usize), u64>> = vec![BTreeMap::new(); n + 1];
    // For each Group, the links that leave it: (item inside, node outside).
    let mut leaving: Vec<BTreeMap<(usize, usize), u64>> = vec![BTreeMap::new(); n + 1];
    for l in &input.links {
        if l.a >= n
            || l.b >= n
            || depth[l.a].is_none()
            || depth[l.b].is_none()
            || Some(l.a) == input.root
            || Some(l.b) == input.root
        {
            continue;
        }
        let (ca, cb) = (chain(l.a), chain(l.b));
        let mut k = 0;
        while k < ca.len() && k < cb.len() && ca[k] == cb[k] {
            k += 1;
        }
        if k == ca.len() || k == cb.len() {
            continue;
        }
        let g = if k == 0 { root_slot } else { ca[k - 1] };
        let (ia, ib) = (index_in_parent[ca[k]], index_in_parent[cb[k]]);
        let w = u64::from(l.weight.max(1));
        *lifted[g].entry((ia.min(ib), ia.max(ib))).or_insert(0) += w;
        for (inner, outer, c) in [(&ca, l.b, &ca), (&cb, l.a, &cb)] {
            for m in k..inner.len() - 1 {
                let item = index_in_parent[c[m + 1]];
                *leaving[inner[m]].entry((item, outer)).or_insert(0) += w;
            }
        }
    }

    let mut groups: Vec<usize> = (0..=n)
        .filter(|&g| {
            depth[g].is_some()
                && (g == root_slot || matches!(input.nodes[g].kind, Kind::Group { .. }))
        })
        .collect();
    groups.sort_by_key(|&g| (std::cmp::Reverse(depth[g].unwrap_or(0)), g));
    let total = groups.len();

    let mut boxes = vec![GroupBox::default(); n + 1];
    let mut placements: Vec<Option<Placement>> = vec![None; n];
    for (done, &g) in groups.iter().enumerate() {
        ctx.check()?;
        let items = &kids[g];
        if items.is_empty() {
            boxes[g] = GroupBox {
                w: p.tile_w,
                h: p.tile_h,
                ox: 0,
                oy: 0,
            };
        } else {
            let mut sizes = Vec::with_capacity(items.len());
            let mut off = Vec::with_capacity(items.len());
            let mut fixed_at: Vec<Option<(i64, i64)>> = Vec::with_capacity(items.len());
            for &c in items {
                let (w, h, ox, oy) = match input.nodes[c].kind {
                    Kind::Leaf { w, h } => (w, h, 0, 0),
                    Kind::Group { collapsed: true } => (p.tile_w, p.tile_h, 0, 0),
                    Kind::Group { collapsed: false } => {
                        let b = boxes[c];
                        (b.w, b.h, b.ox, b.oy)
                    }
                };
                sizes.push((w, h));
                off.push((ox, oy));
                fixed_at.push(match input.nodes[c].existing {
                    Some((x, y)) if input.keep_existing => Some((x + ox, y + oy)),
                    _ => None,
                });
            }
            let any_fixed = fixed_at.iter().any(Option::is_some);
            let links: Vec<(usize, usize, i64)> = lifted[g]
                .iter()
                .map(|(&(a, b), &w)| (a, b, force::link_weight(w)))
                .collect();
            let pos = place(&ctx, &sizes, &fixed_at, &links, grid_only)?;
            let (minx, miny, maxx, maxy) = pack::bounds(&sizes, &pos);
            let project = g == n;
            let pad = if project { 0 } else { p.pad };
            let top = if project { 0 } else { p.pad + p.header };
            let shift = if any_fixed {
                (0, 0)
            } else {
                (pad - minx, top - miny)
            };
            for (k, &c) in items.iter().enumerate() {
                placements[c] = Some(Placement {
                    x: pos[k].0 + shift.0 - off[k].0,
                    y: pos[k].1 + shift.1 - off[k].1,
                    w: sizes[k].0,
                    h: sizes[k].1,
                    ox: off[k].0,
                    oy: off[k].1,
                    placed: fixed_at[k].is_none(),
                });
            }
            boxes[g] = GroupBox {
                w: (maxx - minx) + 2 * pad,
                h: (maxy - miny) + pad + top,
                ox: if any_fixed { minx - pad } else { 0 },
                oy: if any_fixed { miny - top } else { 0 },
            };
        }
        if let Some(cb) = opts.progress.as_deref_mut() {
            cb(Progress {
                groups_done: done + 1,
                groups_total: total,
            });
        }
    }
    if !grid_only && !input.keep_existing {
        refine::refine(
            &ctx,
            &refine::Shape {
                input,
                kids: &kids,
                depth: &depth,
                lifted: &lifted,
                leaving: &leaving,
            },
            &mut placements,
            &boxes,
        )?;
    }
    // A Group's own box is known only after its children were arranged.
    for (i, pl) in placements.iter_mut().enumerate() {
        if let (Some(pl), Kind::Group { collapsed: false }) = (pl.as_mut(), &input.nodes[i].kind) {
            let b = boxes[i];
            (pl.w, pl.h, pl.ox, pl.oy) = (b.w, b.h, b.ox, b.oy);
        }
    }
    let root = input.root.map(|r| {
        let b = boxes[r];
        Placement {
            x: 0,
            y: 0,
            w: b.w,
            h: b.h,
            ox: b.ox,
            oy: b.oy,
            placed: true,
        }
    });
    Ok(Arrangement { placements, root })
}

/// Top-left positions for one flat problem.
fn place(
    ctx: &Ctx,
    sizes: &[(i64, i64)],
    fixed_at: &[Option<(i64, i64)>],
    links: &[(usize, usize, i64)],
    grid_only: bool,
) -> Result<Vec<(i64, i64)>, Cancelled> {
    let n = sizes.len();
    let gap = ctx.p.gap;
    let fixed: Vec<bool> = fixed_at.iter().map(Option::is_some).collect();
    let any_fixed = fixed.iter().any(|&f| f);
    let plain = pack::grid_pack(sizes, gap);
    let mut init = plain.clone();
    if any_fixed {
        // Fixed items stay; the free ones start in a grid below them.
        let (mut minx, mut maxy) = (i64::MAX, i64::MIN);
        for k in 0..n {
            if let Some(p) = fixed_at[k] {
                minx = minx.min(p.0);
                maxy = maxy.max(p.1 + sizes[k].1);
            }
        }
        let free: Vec<usize> = (0..n).filter(|&k| !fixed[k]).collect();
        let fsizes: Vec<(i64, i64)> = free.iter().map(|&k| sizes[k]).collect();
        let fpos = pack::grid_pack(&fsizes, gap);
        for (fi, &k) in free.iter().enumerate() {
            init[k] = (
                pack::snap(minx) + fpos[fi].0,
                pack::snap_up(maxy + gap) + fpos[fi].1,
            );
        }
        for k in 0..n {
            if let Some(p) = fixed_at[k] {
                init[k] = p;
            }
        }
    }
    if grid_only || (!any_fixed && (n < 3 || links.is_empty())) {
        return Ok(init);
    }
    if !any_fixed {
        // Start from a grid in which linked items are neighbours.
        let order = pack::linked_order(n, links);
        init = pack::shelves(&order, sizes, gap, pack::ceil_sqrt(n));
    }
    let pr = force::Problem {
        sizes,
        links,
        fixed: &fixed,
        init: &init,
        hot: 60,
    };
    let mut pos = force::run(ctx, &pr)?;
    pack::remove_overlaps(ctx, sizes, &fixed, &mut pos)?;
    if any_fixed {
        return Ok(pos);
    }
    pack::compact(ctx, sizes, &mut pos)?;
    // The force result must not take more room than the plain grid; if it
    // does, keep its neighbourhoods but pack them in rows.
    let grid_area = pack::area(sizes, &plain);
    if pack::area(sizes, &pos) * 100 <= grid_area * 110 {
        return Ok(pos);
    }
    let rows = pack::ordered_pack(sizes, &pos, gap);
    if pack::area(sizes, &rows) <= grid_area {
        Ok(rows)
    } else if pack::area(sizes, &init) <= grid_area {
        Ok(init)
    } else {
        Ok(plain)
    }
}
