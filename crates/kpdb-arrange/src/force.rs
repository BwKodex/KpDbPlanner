//! The force step of one flat problem. Fixed-point integers (1/16 unit),
//! integer square root: no floating point, so results are identical on
//! every platform.

use std::collections::BTreeMap;

use crate::pack::snap;
use crate::{Cancelled, Ctx};

const FP: i64 = 16;

/// Exact integer square root (floor).
pub(crate) fn isqrt(n: i64) -> i64 {
    if n < 2 {
        return n.max(0);
    }
    // The float is only a starting guess; the loops make the result exact.
    let mut x = (n as f64).sqrt() as i64;
    while x * x > n {
        x -= 1;
    }
    while (x + 1) * (x + 1) <= n {
        x += 1;
    }
    x
}

/// Link weight in permille: `sqrt(count)` capped at 3, so a table with many
/// foreign keys to the same neighbour does not dominate.
pub(crate) fn link_weight(count: u64) -> i64 {
    isqrt((count.min(1_000_000) as i64) * 1_000_000).min(10000)
}

pub(crate) struct Problem<'a> {
    pub sizes: &'a [(i64, i64)],
    /// (a, b, weight in permille)
    pub links: &'a [(usize, usize, i64)],
    pub fixed: &'a [bool],
    /// Starting top-left positions.
    pub init: &'a [(i64, i64)],
    /// Largest step at the start, in units (it cools down from there).
    pub hot: i64,
}

/// Run the force iterations; returns snapped top-left positions (fixed
/// items keep their starting position). Overlaps may remain.
pub(crate) fn run(ctx: &Ctx, pr: &Problem) -> Result<Vec<(i64, i64)>, Cancelled> {
    let n = pr.sizes.len();
    let gap = ctx.p.gap * FP;
    let mut c: Vec<(i64, i64)> = (0..n)
        .map(|i| {
            (
                pr.init[i].0 * FP + pr.sizes[i].0 * FP / 2,
                pr.init[i].1 * FP + pr.sizes[i].1 * FP / 2,
            )
        })
        .collect();
    let rad: Vec<i64> = pr
        .sizes
        .iter()
        .map(|s| isqrt((s.0 * FP) * (s.0 * FP) + (s.1 * FP) * (s.1 * FP)) / 2)
        .collect();
    let maxr = rad.iter().copied().max().unwrap_or(0);
    let cell = 2 * maxr + 2 * gap;
    let iters: i64 = if n <= 100 {
        400
    } else if n <= 1000 {
        250
    } else {
        150
    };
    let mut wsum = vec![0i64; n];
    for &(a, b, w) in pr.links {
        wsum[a] += w;
        wsum[b] += w;
    }
    for w in &mut wsum {
        *w = (*w).max(1000);
    }
    for it in 0..iters {
        ctx.check()?;
        let temp = (pr.hot * (iters - it) / iters + 2) * FP;
        let mut acc = vec![(0i64, 0i64); n];
        for &(i, j, w) in pr.links {
            let (dx, dy) = (c[j].0 - c[i].0, c[j].1 - c[i].1);
            let dist = isqrt(dx * dx + dy * dy).max(1);
            let ideal = rad[i] + rad[j] + gap;
            if dist > ideal {
                let s = dist - ideal;
                let (fx, fy) = (dx * s / dist * w, dy * s / dist * w);
                acc[i].0 += fx;
                acc[i].1 += fy;
                acc[j].0 -= fx;
                acc[j].1 -= fy;
            }
        }
        // Average pull towards the linked neighbours, at a quarter gain.
        let mut d: Vec<(i64, i64)> = (0..n)
            .map(|i| (acc[i].0 / (wsum[i] * 4), acc[i].1 / (wsum[i] * 4)))
            .collect();
        let mut cells: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
        for (i, p) in c.iter().enumerate() {
            cells
                .entry((p.0.div_euclid(cell), p.1.div_euclid(cell)))
                .or_default()
                .push(i);
        }
        for i in 0..n {
            let (cx, cy) = (c[i].0.div_euclid(cell), c[i].1.div_euclid(cell));
            for ox in -1..=1 {
                for oy in -1..=1 {
                    let Some(v) = cells.get(&(cx + ox, cy + oy)) else {
                        continue;
                    };
                    for &j in v {
                        if j <= i {
                            continue;
                        }
                        let (dx, dy) = (c[j].0 - c[i].0, c[j].1 - c[i].1);
                        let dist = isqrt(dx * dx + dy * dy);
                        let min_d = rad[i] + rad[j] + gap;
                        if dist < min_d {
                            let push = (min_d - dist) / 4;
                            let (ux, uy) = if dist < 16 {
                                (if (i + j) % 2 == 0 { FP } else { -FP }, 0)
                            } else {
                                (dx * FP / dist, dy * FP / dist)
                            };
                            d[i].0 -= ux * push / FP;
                            d[i].1 -= uy * push / FP;
                            d[j].0 += ux * push / FP;
                            d[j].1 += uy * push / FP;
                        }
                    }
                }
            }
        }
        let (mut mx, mut my) = (0i64, 0i64);
        for p in &c {
            mx += p.0;
            my += p.1;
        }
        mx /= n as i64;
        my /= n as i64;
        for i in 0..n {
            if pr.fixed[i] {
                continue;
            }
            d[i].0 += (mx - c[i].0) / 500;
            d[i].1 += (my - c[i].1) / 500;
            let s = isqrt(d[i].0 * d[i].0 + d[i].1 * d[i].1);
            if s > temp {
                d[i].0 = d[i].0 * temp / s;
                d[i].1 = d[i].1 * temp / s;
            }
            c[i].0 += d[i].0;
            c[i].1 += d[i].1;
        }
    }
    Ok((0..n)
        .map(|i| {
            if pr.fixed[i] {
                pr.init[i]
            } else {
                (
                    snap((c[i].0 - pr.sizes[i].0 * FP / 2).div_euclid(FP)),
                    snap((c[i].1 - pr.sizes[i].1 * FP / 2).div_euclid(FP)),
                )
            }
        })
        .collect())
}
