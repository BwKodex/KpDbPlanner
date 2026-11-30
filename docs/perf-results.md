# Canvas performance results (ticket #53)

How to reproduce, what was measured, and what is gated in CI. The decision about IPC formats is in `docs/adr/0010-delta-scenes-over-json-ipc-not-a-binary-channel.md`.

## What was and was not measured

* **Measured, on macOS only** (a laptop, WKWebView, release builds, a hidden window; 2026-11-29): everything in the tables below. A hidden window gets no animation frames, so these are CPU and layout costs of each step, not frames on a screen; style/layout is forced after each step, painting is not.
* **Not measured: Windows (WebView2) and Linux (WebKitGTK).** "Smooth on all three operating systems" is therefore **unverified** for two of the three. The `webview-perf` job in `.github/workflows/ci.yml` would print the same report on all three runners; it is **unrun** (it has never executed on GitHub) and informational only (headless VMs without a GPU say little about a desktop).
* The Node draw-cost check and the core budgets run in CI on Ubuntu only (shared runners differ too much between operating systems for a timing gate).

## How to reproduce

```sh
# the synthetic 5,000-Table Project (with a Layout)
cargo run --release -p kpdb-app --example sample_project -- /tmp/full full
# the real webview: open -> first draw, IPC, redraw per zoom, pan, zoom, drag steps (release build!)
cd crates/kpdb-app && npm ci && npm run tauri -- build --no-bundle && cd ../..
KPDB_SMOKE=perf target/release/kpdb-app /tmp/full
# core-side timings, scene size, a drag step as move_node + scene_update
cargo run --release -p kpdb-app --example scene_json -- /tmp/full /tmp/scene.json
# Node draw cost and delta-apply cost on that scene
cd crates/kpdb-app && KPDB_SCENE=/tmp/scene.json npx vitest run src/canvas/perf
# the core budgets (open, apply/undo/redo, Layout commands) and the canvas budgets
cargo run --release -p kpdb-bench
cargo test --release -p kpdb-app --test canvas_perf -- --ignored --nocapture
```

A debug build's Rust side is 5 to 10 times slower (a drag step took 226 + 662 ms); only release numbers mean anything.

## Results: real webview, 5,000 Tables, 50,000 Fields

Before = `integration/kpdbplanner-v1` at `9af513e` with the same measurement tool; after = this branch. Three runs each, interleaved; the range is min to max of the three medians.

| Measurement | Before | After |
| --- | --- | --- |
| Open: request to Group tree and headers (`open_project`, includes reading the Project) | 296-308 ms | 282-293 ms |
| Open: request to scene fetched | 324-335 ms | 302-313 ms |
| Open: request to first draw | 327-338 ms | 305-317 ms |
| `summary` IPC (Group tree and 5,200 object headers, 0.6 MB) | 12-13 ms | 7-9 ms |
| `object_details` IPC (on demand) | 5-8 ms | 2-3 ms |
| `table_fields` IPC (60 Tables, on demand at Fields zoom) | 1 ms | 1 ms |
| Full scene fetch (5,450 nodes, 4,650 links, 1.6 MB JSON) | 26-55 ms (noisy) | 17-20 ms |
| Redraw, JS, any zoom level (fit to 2.0) | 0-3 ms | 0-3 ms |
| Redraw plus forced layout, worst level (0.1, 1,700 boxes) | 11 ms | 11 ms |
| Pan, 200 mouse-move steps at 0.2 and 1.0 (9 redraws as the margin is left) | median 0-1 ms, p95 1-3 ms, max 6 ms | same |
| Zoom, 60 wheel steps (each redraws) | median 2-3 ms, p95 28-36 ms, max 35-51 ms | median 2 ms, p95 15-31 ms, max 35-38 ms |
| Table drag step, until the scene shown is updated | 48-50 ms (20-21 steps/s) | 27-28 ms (36-37 steps/s) |
| `move_node` alone | 19-22 ms | 11 ms |
| Group drag step (100 Tables), until the scene shown is updated | 48-50 ms | 27 ms, and the Group moves under the pointer at once (preview) |
| Full scene reply against an empty delta (same core work) | 11 ms against 6 ms | |
| Delta of one dragged Table | n/a | 311 bytes against 1.7 MB |

Pan costs nothing between redraws: a pan step only changes a `transform`. The zoom sweep's slow steps (15 to 37 ms, 2 to 3 of 60) all come at the end of the sweep after many frames were thrown away and look like garbage collection; the redraw itself is 2 to 7 ms for the same frames. They were not investigated further.

## Results: core (`kpdb-bench`, release, 5,000 Tables, a Layout exists)

Same machine and conditions, base commit against this branch.

| Command | Before | After | Gate |
| --- | --- | --- | --- |
| Resolve the Layout | 7.1-7.7 ms | 1.8-1.9 ms | 75 ms (was 100, briefly 50) |
| `MoveObject` to another Group | 43-44 ms | 12-13 ms | 75 ms (was 100, briefly 50) |
| `BulkMoveObjects` (20 Tables) | 521-532 ms | 25-35 ms | 125 ms (was not gated) |
| `DeleteGroup`, 125 Tables move to the parent | 631-644 ms | 26-33 ms | 125 ms (was not gated) |
| `MoveNode` (a drag step) | 17 ms | 9.5 ms | 75 ms (was 100, briefly 50) |
| `SetCollapsed` | 35 ms | 9.5 ms | 75 ms (was 100, briefly 50) |
| Open (single / split) | 256 / 322 ms | 245 / 313 ms | 2,000 ms |

How the thresholds were chosen is written next to them in `crates/kpdb-bench/src/main.rs` and `crates/kpdb-app/tests/canvas_perf.rs`: a gate is the product budget (50 ms) for ordinary commands and, for commands that touch a whole Layout, bulk work and two-call steps, 1.5 to 3.5 times it; CI runners are 2 to 3.6 times slower than the laptop, and a gate that cannot tell a regression to whole-Project work (0.5 s and up) from noise is useless, while one at 1.5 times the local figure is flaky.

The product budget itself (a command under 50 ms) is judged on the laptop figures above. The CI gates are regression detectors for a noisy shared runner. A 50 ms gate on the Layout commands failed once on an Ubuntu runner (`MoveObject` 50.3 ms, 14 ms locally; `BulkMoveObjects` of 20 Tables in a split Project with no Layout 55.3 ms, 24 ms locally), so the Layout gate is 75 ms and bulk moves have the 125 ms bulk gate with or without a Layout.

`canvas_perf` (release, same Project): summary 2.4 ms, object details 1.5 ms, scene 5.1 ms, a drag step as `move_node` plus a delta `scene_update` 22 ms (gate 100 ms for the two calls, 50 ms for single calls).

## Results: Node draw cost (`src/canvas/perf.test.ts`)

Building a frame's markup takes 0.13 to 0.43 ms at every zoom level from "fit" to 2.0 (250 to 1,997 nodes drawn of 5,450, 94 to 206 KB of markup); applying a one-node delta to the cached scene takes 0.0 to 0.3 ms. Gates: 20 ms per frame, fewer than half of all nodes drawn, 10 ms per delta, chosen at about 40 to 100 times the measurement so that only "draws or copies everything" fails.

## What was done about each acceptance criterion

* **Panning and zooming stay smooth.** Virtualisation (only nodes in view plus a margin are drawn) and level of detail already existed (#30) and hold at 5,000 Tables: 0 to 3 ms of JavaScript per redraw. No further rendering change was needed. Verified on macOS only (see above).
* **Opening shows the Group tree promptly and loads details on demand.** The tree and headers arrive about 0.3 s after the request, which is almost all `Session::open` reading 5,000 Tables (gated at 2 s); the scene follows 20 ms later and details and Fields load per Object (2 to 3 ms and 1 ms). The summary stays one 0.6 MB reply; splitting it further was not worth the 3 to 5 ms it takes.
* **JSON against binary is measured and recorded**: ADR 0010.
* **Measured results and CI**: this file, `kpdb-bench` (tightened gates and new gates for bulk commands), `canvas_perf`, the Node draw-cost check, and the unrun cross-OS `webview-perf` job.
