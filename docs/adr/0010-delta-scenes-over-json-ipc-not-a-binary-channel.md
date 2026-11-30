# The canvas gets delta scenes over JSON IPC; a binary channel was measured and not adopted

At 5,000 Tables the canvas asked the core for the whole scene (about 5,450 nodes and 4,650 links, 1.7 MB of JSON) after every change event, including every step of a drag. ADR 0005 said a binary channel would follow "if the canvas prototype shows JSON is too slow". We measured JSON against a compact binary channel in the real webview (WKWebView on macOS, release build, the synthetic 5,000-Table Project with a Layout) and chose **delta scenes over the existing JSON command**: `scene_update(theme, have)` returns either the full scene or only the nodes that changed since the scene the frontend already holds, and the frontend applies it to a cache the controller owns. The frontend still never edits a model of its own (ADR 0005): the cache is a render cache, any doubt (open, a `reset` change event, another theme, a serial that does not match, a node it does not know) falls back to a full scene, and the full scene replaces the cache outright. This record also says where the time went, because it was not where we expected.

## What was measured

All numbers are medians of at least 9 runs, release builds, macOS (a laptop), real webview with a hidden window (`KPDB_SMOKE=perf`, see `docs/perf-results.md`). The binary experiment is commit `3244703` on this branch (`scene_bin.rs`, `sceneBin.ts`); it was removed afterwards.

| Full scene, 5,000 Tables | JSON (`invoke`) | raw JSON bytes + `TextDecoder` + `JSON.parse` | compact binary + decode |
| --- | --- | --- | --- |
| size | 1.62 MB | 1.70 MB | 0.57 MB |
| time, core as it was before this ticket | 27 ms | 37-47 ms | 25-28 ms |
| time, after the core work below | 10 ms | not measured again | 7 ms |

The binary encoding (string table, `i32` columns, one `TextDecoder` call for all strings) decoded to exactly the JSON scene (checked in the measurement). Wire and parse cost is small next to the time the core spends *building* the scene: it saved about 2 ms of 27 and 3 ms of 10. Raw bytes through a JSON round trip were slower than plain `invoke`. Delta scenes, by contrast, remove the work instead of making it cheaper: with the core's scene build unchanged, a full reply took 11 ms and an empty delta 6 ms, and a delta for one dragged Table is 311 bytes instead of 1.7 MB, which also removes the 1.7 MB of garbage per drag step.

The earlier ticket (#30) put a drag step at about 70 ms (20 ms `move_node`, 52 ms scene fetch and parse), and blamed the payload. Re-measuring showed two other things. The 52 ms most likely included a second scene fetch racing the first (the change event also triggers one; we did not reproduce the old harness exactly, the old and new harness agree on 48-50 ms per step end to end), and most of the rest was core time: parsing the 5,000-entry Layout three times per drag step, a scan of every Group for every Object while resolving (5,200 x 250 comparisons) and a Group-tree walk per Object in the listing. Those were fixed in `kpdb-core` (resolve 7.3 to 1.9 ms, summary 6 to 3 ms, object details 5 to 2 ms, MoveObject 43 to 12 ms, bulk moves 520 ms to 25 ms) and account for most of the improvement in the table below. The honest split for a Table drag step in the webview is: core command 20 to 11 ms, scene 28 to 16 ms (of which delta transport saves about 5 ms).

| Table drag step, until the scene shown is updated | before | after |
| --- | --- | --- |
| median over 3 runs | 48-50 ms (20-21 steps/s) | 27-28 ms (36-37 steps/s) |

## Decision

* **Delta scenes, JSON transport.** The exact diff is computed in the core against the scene it last sent (`src/scene_delta.rs`), not guessed from `changed_ids`, so a Group whose derived size or tile followed a Table is included. A delta is only sent when the set of drawn nodes, their order, the hidden list, the links, the label colour and the Layout name are unchanged; collapsing or hiding a Group, a theme change or a reopened Project send a full scene. The frontend applies it in `sceneDelta.ts`, checked against updates the Rust core really produced (`tests/scene_delta.rs` writes a fixture the TypeScript test replays) and by a differential test that drives random edits and compares the applied scene with the full scene after every step.
* **No binary channel now.** It saved 2 to 3 ms per full scene on a path that is now rare (open, reset, collapse), cost a second codec in two languages that must be kept in step with the types, and gave up the generated TypeScript types for that payload. Revisit if the scene grows by an order of magnitude, if a platform's webview turns out to have a much slower JSON path (Windows WebView2 and WebKitGTK are unmeasured, see `docs/perf-results.md`), or if the full-scene fallback becomes common.
* **Group-header drags get the optimistic preview Table drags already had**: the Group and every drawn descendant are translated at once, from the scene being drawn, so the offset shrinks to nothing as the core's answers arrive. The round trip (27 ms) is no longer on the path between the pointer and the screen.

## Consequences

* The scene the core remembers as sent is per application, not per window: a second window would need its own serial. The app has one window; a stale or foreign serial costs one full scene, never a wrong one.
* `scene` (full, no serial) stays for printing and the measurement tool.
* Virtualisation and level of detail were already in place from #30 (nodes off screen are not drawn, boxes below a pixel size and links below a zoom are dropped); in Node a frame builds in 0.1 to 0.5 ms and in the webview redraws cost 0 to 3 ms at every zoom, so nothing further was added. The remaining spikes are occasional 15 to 35 ms frames in a zoom sweep, which look like garbage collection and are listed in `docs/perf-results.md`.
