//! Top-down refinement with terminal propagation. The bottom-up pass knows
//! nothing of where a Group's outside neighbours end up, so Tables with
//! links leaving their Group (hubs above all) are placed blindly. Once
//! every Group has a place, the children of each Group swap slots when that
//! shortens their links, counting the outside neighbours as fixed points.
//! Slots and the Group's box never change, so nothing can start to overlap.

use std::collections::BTreeMap;

use crate::force::{self, isqrt};
use crate::{Cancelled, Ctx, GroupBox, Kind, Placement};

pub(crate) struct Shape<'a> {
    pub input: &'a crate::Input,
    pub kids: &'a [Vec<usize>],
    pub depth: &'a [Option<usize>],
    pub lifted: &'a [BTreeMap<(usize, usize), u64>],
    pub leaving: &'a [BTreeMap<(usize, usize), u64>],
}

/// Groups with more children than this are left as the bottom-up pass made
/// them (the swap search is quadratic).
const MAX_ITEMS: usize = 1500;

/// Absolute anchors of every placed node.
fn anchors(sh: &Shape, order: &[usize], placements: &[Option<Placement>]) -> Vec<(i64, i64)> {
    let n = sh.input.nodes.len();
    let mut a = vec![(0i64, 0i64); n];
    for &i in order {
        let Some(p) = placements[i] else { continue };
        let base = match sh.input.nodes[i].parent {
            Some(g) if Some(g) != sh.input.root => a[g],
            _ => (0, 0),
        };
        a[i] = (base.0 + p.x, base.1 + p.y);
    }
    a
}

fn dist(a: (i64, i64), b: (i64, i64)) -> i64 {
    isqrt((a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1))
}

/// Where an item's neighbour is: another item, or a fixed point.
#[derive(Clone, Copy)]
enum To {
    Item(usize),
    Point((i64, i64)),
}

pub(crate) fn refine(
    ctx: &Ctx,
    sh: &Shape,
    placements: &mut [Option<Placement>],
    boxes: &[GroupBox],
) -> Result<(), Cancelled> {
    let n = sh.input.nodes.len();
    let p = ctx.p;
    let mut by_depth: Vec<usize> = (0..n).filter(|&i| sh.depth[i].is_some()).collect();
    by_depth.sort_by_key(|&i| (sh.depth[i], i));
    let groups: Vec<usize> = by_depth
        .iter()
        .copied()
        .filter(|&g| {
            matches!(sh.input.nodes[g].kind, Kind::Group { collapsed: false })
                && !sh.leaving[g].is_empty()
                && (2..=MAX_ITEMS).contains(&sh.kids[g].len())
        })
        .collect();
    let mut level = usize::MAX;
    let mut anc = Vec::new();
    for g in groups {
        ctx.check()?;
        if sh.depth[g] != Some(level) {
            level = sh.depth[g].unwrap_or(0);
            anc = anchors(sh, &by_depth, placements);
        }
        let items = &sh.kids[g];
        let k = items.len();
        let sizes: Vec<(i64, i64)> = items
            .iter()
            .map(|&c| {
                let pl = placements[c].expect("placed");
                (pl.w, pl.h)
            })
            .collect();
        let mut pos: Vec<(i64, i64)> = items
            .iter()
            .map(|&c| {
                let pl = placements[c].expect("placed");
                (pl.x + pl.ox, pl.y + pl.oy)
            })
            .collect();
        let old = boxes[g];
        let mut adj: Vec<Vec<(To, i64)>> = vec![Vec::new(); k];
        for (&(a, b), &w) in &sh.lifted[g] {
            let wq = force::link_weight(w);
            adj[a].push((To::Item(b), wq));
            adj[b].push((To::Item(a), wq));
        }
        for (&(item, outer), &w) in &sh.leaving[g] {
            let Some(op) = placements[outer] else { continue };
            let real = (
                anc[outer].0 + op.ox + op.w / 2 - anc[g].0,
                anc[outer].1 + op.oy + op.h / 2 - anc[g].1,
            );
            adj[item].push((To::Point(real), force::link_weight(w)));
        }
        let centre = |i: usize, at: (i64, i64)| (at.0 + sizes[i].0 / 2, at.1 + sizes[i].1 / 2);
        // Cost of the links of `i` (at `ai`) and `j` (at `aj`), the link
        // between them counted once.
        let incident = |pos: &[(i64, i64)], i: usize, ai: (i64, i64), j: usize, aj: (i64, i64)| {
            let mut t = 0;
            let (ci, cj) = (centre(i, ai), centre(j, aj));
            for &(to, w) in &adj[i] {
                t += w
                    * match to {
                        To::Item(o) if o == j => dist(ci, cj),
                        To::Item(o) => dist(ci, centre(o, pos[o])),
                        To::Point(q) => dist(ci, q),
                    }
                    / 1000;
            }
            for &(to, w) in &adj[j] {
                t += w
                    * match to {
                        To::Item(o) if o == i => 0,
                        To::Item(o) => dist(cj, centre(o, pos[o])),
                        To::Point(q) => dist(cj, q),
                    }
                    / 1000;
            }
            t
        };
        let fits = |pos: &[(i64, i64)], i: usize| {
            let at = pos[i];
            let (w, h) = sizes[i];
            let in_box = at.0 >= p.pad
                && at.1 >= p.pad + p.header
                && at.0 + w <= old.w - p.pad
                && at.1 + h <= old.h - p.pad;
            in_box
                && (0..k).filter(|&o| o != i).all(|o| {
                    let (ow, oh) = sizes[o];
                    let m = p.margin;
                    at.0 >= pos[o].0 + ow + m
                        || pos[o].0 >= at.0 + w + m
                        || at.1 >= pos[o].1 + oh + m
                        || pos[o].1 >= at.1 + h + m
                })
        };
        let mut improved = false;
        for _pass in 0..12 {
            let mut changed = false;
            for i in 0..k {
                ctx.check()?;
                if adj[i].is_empty() {
                    continue;
                }
                let mut best: Option<(i64, usize)> = None;
                for j in 0..k {
                    if j == i {
                        continue;
                    }
                    let before = incident(&pos, i, pos[i], j, pos[j]);
                    let after = incident(&pos, i, pos[j], j, pos[i]);
                    if after < before && best.is_none_or(|(d, _)| after - before < d) {
                        // Each lands in the other's slot, top-left aligned.
                        let mut trial = pos.clone();
                        trial.swap(i, j);
                        if fits(&trial, i) && fits(&trial, j) {
                            best = Some((after - before, j));
                        }
                    }
                }
                if let Some((_, j)) = best {
                    pos.swap(i, j);
                    changed = true;
                    improved = true;
                }
            }
            if !changed {
                break;
            }
        }
        if !improved {
            continue;
        }
        for (i, &c) in items.iter().enumerate() {
            let pl = placements[c].as_mut().expect("placed");
            pl.x = pos[i].0 - pl.ox;
            pl.y = pos[i].1 - pl.oy;
        }
        // Anchors inside this Group moved; later levels recompute them.
        level = usize::MAX;
    }
    Ok(())
}
