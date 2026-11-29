//! Core-side cost of what the canvas asks for, on the synthetic 5,000-Table
//! Project with a Layout (ticket #53). Ignored by default because the
//! numbers only mean something in release mode; CI runs
//! `cargo test --release -p kpdb-app --test canvas_perf -- --ignored`.
//!
//! Single calls are gated at the 50 ms product budget; a drag step is two
//! calls (the command, then the scene update) and is gated at twice that.
//! Measured
//! locally (release, 2023 laptop): summary 3 ms, object details 2 ms, scene
//! 5 ms, a drag step (move_node + scene_update) 10 + 13 ms, a delta of one
//! node 311 bytes against 1.7 MB for the full scene. Shared CI runners are
//! 2-3x slower, so each gate keeps 4-20x headroom. Each figure is the best
//! of several runs, which rejects scheduler noise.

use std::path::Path;
use std::time::{Duration, Instant};

use kpdb_app::{AppCore, SceneUpdate, ThemeName};
use kpdb_bench::{table_id, Shape, APPLY_BUDGET_MS};

fn best<T>(n: usize, mut f: impl FnMut() -> T) -> Duration {
    (0..n)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(f());
            t.elapsed()
        })
        .min()
        .unwrap()
}

fn gate(what: &str, took: Duration) {
    gate_at(what, took, APPLY_BUDGET_MS);
}

fn gate_at(what: &str, took: Duration, limit_ms: u128) {
    println!("{what:<44} {:>8.2} ms", took.as_secs_f64() * 1000.0);
    assert!(
        took.as_millis() < limit_ms,
        "{what}: {took:?} exceeds the {limit_ms} ms budget"
    );
}

#[test]
#[ignore = "release-mode performance gate; see the module docs"]
fn the_canvas_stays_within_budget_at_5000_tables() {
    let dir = std::env::temp_dir().join(format!("kpdb-canvas-perf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    kpdb_bench::generate(&Shape::full(false), &dir).unwrap();
    let app = AppCore::new();
    app.open_project(Path::new(&dir)).unwrap();

    gate(
        "summary (Group tree + headers)",
        best(5, || app.summary().unwrap()),
    );
    gate(
        "object details (on demand)",
        best(5, || app.object_details(&table_id(2500)).unwrap()),
    );
    gate("scene", best(5, || app.scene(ThemeName::Light).unwrap()));

    let mut serial = match app.scene_update(ThemeName::Light, None).unwrap() {
        SceneUpdate::Full { serial, .. } => serial,
        SceneUpdate::Delta { .. } => panic!("the first update is a full scene"),
    };
    let id = table_id(900);
    let mut step = Duration::MAX;
    let mut delta_nodes = 0;
    for i in 1..=8 {
        let t = Instant::now();
        app.move_node(&id, 8 * i, 64, true).unwrap();
        match app.scene_update(ThemeName::Light, Some(serial)).unwrap() {
            SceneUpdate::Delta {
                serial: s, nodes, ..
            } => {
                serial = s;
                delta_nodes = nodes.len();
            }
            SceneUpdate::Full { .. } => panic!("a drag step must be a delta"),
        }
        step = step.min(t.elapsed());
    }
    app.end_drag().unwrap();
    gate_at(
        "drag step (move_node + scene_update delta)",
        step,
        2 * APPLY_BUDGET_MS,
    );
    // the delta of a Table drag names the Table and the Groups around it, not the Project
    assert!(
        (1..50).contains(&delta_nodes),
        "{delta_nodes} nodes in one drag step's delta"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
