//! Rectangle packing helpers: grid packing, overlap removal, compaction.
//! Integers only.

use crate::{Cancelled, Ctx};

pub(crate) const GRID: i64 = 8;

pub(crate) fn snap(v: i64) -> i64 {
    (v + GRID / 2).div_euclid(GRID) * GRID
}

pub(crate) fn snap_up(v: i64) -> i64 {
    (v + GRID - 1).div_euclid(GRID) * GRID
}

pub(crate) fn ceil_sqrt(n: usize) -> usize {
    let mut r = 0;
    while r * r < n {
        r += 1;
    }
    r.max(1)
}

/// Plain row-by-row grid packing with `ceil(sqrt(n))` columns, in item
/// order: the baseline the area acceptance check is measured against.
pub(crate) fn grid_pack(sizes: &[(i64, i64)], gap: i64) -> Vec<(i64, i64)> {
    shelves(
        &(0..sizes.len()).collect::<Vec<_>>(),
        sizes,
        gap,
        ceil_sqrt(sizes.len()),
    )
}

/// Shelf-pack the items in the given order, `cols` per row.
pub(crate) fn shelves(
    order: &[usize],
    sizes: &[(i64, i64)],
    gap: i64,
    cols: usize,
) -> Vec<(i64, i64)> {
    let mut out = vec![(0, 0); sizes.len()];
    let (mut x, mut y, mut row_h, mut in_row) = (0, 0, 0, 0);
    for &i in order {
        if in_row == cols {
            x = 0;
            y += row_h + gap;
            row_h = 0;
            in_row = 0;
        }
        out[i] = (x, y);
        x += sizes[i].0 + gap;
        row_h = row_h.max(sizes[i].1);
        in_row += 1;
    }
    out
}

/// Bounding box `(min_x, min_y, max_x, max_y)`.
pub(crate) fn bounds(sizes: &[(i64, i64)], pos: &[(i64, i64)]) -> (i64, i64, i64, i64) {
    let mut b = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for (s, p) in sizes.iter().zip(pos) {
        b = (
            b.0.min(p.0),
            b.1.min(p.1),
            b.2.max(p.0 + s.0),
            b.3.max(p.1 + s.1),
        );
    }
    b
}

pub(crate) fn area(sizes: &[(i64, i64)], pos: &[(i64, i64)]) -> i64 {
    let b = bounds(sizes, pos);
    (b.2 - b.0) * (b.3 - b.1)
}

/// Order items by where the force step put them (row bands by y, then x)
/// and shelf-pack them: the area of a grid with link-aware neighbours.
pub(crate) fn ordered_pack(
    sizes: &[(i64, i64)],
    pos: &[(i64, i64)],
    gap: i64,
) -> Vec<(i64, i64)> {
    let n = sizes.len();
    let cols = ceil_sqrt(n);
    let mut by_y: Vec<usize> = (0..n).collect();
    by_y.sort_by_key(|&i| (pos[i].1 + sizes[i].1 / 2, pos[i].0, i));
    let mut order = Vec::with_capacity(n);
    for row in by_y.chunks(cols) {
        let mut row = row.to_vec();
        row.sort_by_key(|&i| (pos[i].0 + sizes[i].0 / 2, i));
        order.extend(row);
    }
    shelves(&order, sizes, gap, cols)
}

/// Push overlapping rectangles apart (keeping `margin` between them), by
/// grid multiples. Items with `fixed[i]` never move.
pub(crate) fn remove_overlaps(
    ctx: &Ctx,
    sizes: &[(i64, i64)],
    fixed: &[bool],
    pos: &mut [(i64, i64)],
) -> Result<(), Cancelled> {
    let margin = ctx.p.margin;
    let n = sizes.len();
    for _ in 0..600 {
        ctx.check()?;
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&i| (pos[i].0, pos[i].1, i));
        let mut moved = false;
        for oi in 0..n {
            let i = order[oi];
            for &j in &order[oi + 1..] {
                if pos[j].0 >= pos[i].0 + sizes[i].0 + margin {
                    break;
                }
                if fixed[i] && fixed[j] {
                    continue;
                }
                let px = pos[i].0 + sizes[i].0 + margin - pos[j].0;
                let (top, bot) = if pos[i].1 <= pos[j].1 { (i, j) } else { (j, i) };
                let py = pos[top].1 + sizes[top].1 + margin - pos[bot].1;
                if px > 0 && py > 0 {
                    if px <= py {
                        let d = snap_up(px);
                        if fixed[j] {
                            pos[i].0 -= d;
                        } else {
                            pos[j].0 += d;
                        }
                    } else {
                        let d = snap_up(py);
                        if fixed[bot] {
                            pos[top].1 -= d;
                        } else {
                            pos[bot].1 += d;
                        }
                    }
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
    Ok(())
}

/// Slide every rectangle left and then up as far as it can go, a few times,
/// closing the holes the force step leaves.
pub(crate) fn compact(
    ctx: &Ctx,
    sizes: &[(i64, i64)],
    pos: &mut [(i64, i64)],
) -> Result<(), Cancelled> {
    let margin = ctx.p.margin;
    let n = sizes.len();
    for _ in 0..3 {
        for axis in 0..2 {
            let get = |p: (i64, i64), a: usize| if a == 0 { p.0 } else { p.1 };
            let size = |i: usize, a: usize| if a == 0 { sizes[i].0 } else { sizes[i].1 };
            let lo = pos.iter().map(|&p| get(p, axis)).min().unwrap_or(0);
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by_key(|&i| (get(pos[i], axis), get(pos[i], 1 - axis), i));
            let mut done: Vec<usize> = Vec::with_capacity(n);
            for (k, &i) in order.iter().enumerate() {
                if k % 64 == 0 {
                    ctx.check()?;
                }
                let o = 1 - axis;
                let mut lim = lo;
                for &j in &done {
                    if get(pos[j], o) < get(pos[i], o) + size(i, o) + margin
                        && get(pos[i], o) < get(pos[j], o) + size(j, o) + margin
                    {
                        lim = lim.max(get(pos[j], axis) + size(j, axis) + margin);
                    }
                }
                let lim = snap_up(lim);
                if lim < get(pos[i], axis) {
                    if axis == 0 {
                        pos[i].0 = lim;
                    } else {
                        pos[i].1 = lim;
                    }
                }
                done.push(i);
            }
        }
    }
    Ok(())
}

/// An item order in which linked items are close: breadth-first from the
/// most connected unvisited item, strongest links first.
pub(crate) fn linked_order(n: usize, links: &[(usize, usize, i64)]) -> Vec<usize> {
    let mut adj: Vec<Vec<(i64, usize)>> = vec![Vec::new(); n];
    let mut degree = vec![0i64; n];
    for &(a, b, w) in links {
        adj[a].push((w, b));
        adj[b].push((w, a));
        degree[a] += w;
        degree[b] += w;
    }
    for list in &mut adj {
        list.sort_by_key(|&(w, i)| (std::cmp::Reverse(w), i));
    }
    let mut starts: Vec<usize> = (0..n).collect();
    starts.sort_by_key(|&i| (std::cmp::Reverse(degree[i]), i));
    let mut seen = vec![false; n];
    let mut order = Vec::with_capacity(n);
    for s in starts {
        if seen[s] {
            continue;
        }
        seen[s] = true;
        let mut queue = std::collections::VecDeque::from([s]);
        while let Some(i) = queue.pop_front() {
            order.push(i);
            for &(_, j) in &adj[i] {
                if !seen[j] {
                    seen[j] = true;
                    queue.push_back(j);
                }
            }
        }
    }
    order
}
