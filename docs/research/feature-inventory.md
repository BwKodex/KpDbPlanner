# Feature inventory: what is verifiably true today

Research for issue #57 (parent map #55). Purpose: let the README make only claims that hold. Checked on commit `db7148d` (`main`), 2026-12-06. Sources are the repo itself: code, `GLOSSARY.md`, `docs/adr/`, `docs/perf-results.md`, `.github/workflows/ci.yml`, and the output of the built `kpdb` binary (`cargo build -p kpdb-cli`, debug build). Terms follow `GLOSSARY.md`.

Legend: **Verified** = I ran it or read the code that does it. **Documented** = stated in a repo doc or code comment, not re-run by me. **Unverified** = claimed somewhere, not provable from the repo.

## 1. Product shape

* Rust workspace of eight crates (`Cargo.toml`, ADR 0011): `kpdb-core`, `kpdb-cli` (binary `kpdb`), `kpdb-arrange`, `kpdb-sync-django`, `kpdb-introspect`, `kpdb-ef`, `kpdb-bench`, `kpdb-app` (Tauri 2 desktop app, TypeScript frontend, `crates/kpdb-app/tauri.conf.json`). Verified.
* Version `0.1.0`, `publish = false` (not on crates.io). MIT licence (`LICENSE.md`, "Copyright (c) 2026 BwKodex"). Verified.
* The Project lives only in the Rust core; the app is a view, the CLI shares the same core (ADR 0005). Documented.
* Distribution: no release workflow and no GitHub Releases exist; `.github/workflows/ci.yml` is the only workflow. The Tauri bundle is configured (`"bundle": {"active": true, "targets": "all"}`) so `npm run tauri -- build` can bundle, but nothing in the repo does it. Verified. The README must not promise installers until a release exists.

## 2. Project format (what the README can say about storage)

* A Project is a folder with `kpdb.toml` (manifest) and optionally `layouts/`, `sync/` (Baselines), and, in split form, one directory per Group with a `group.toml` (ADR 0008). Verified (`kpdb init`, `kpdb convert`, shop-project, `crates/kpdb-core/src/guide.md`).
* `format_version = 1`; `kpdb schema` prints the JSON Schema, checked into `schema/format-v1.schema.json` and diffed in CI. `kpdb migrate [--check]` upgrades older Projects. Verified (CLI help, ci.yml).
* Object kinds: table, view, procedure, trigger, sequence, enum (`kpdb list --kind` possible values). Verified.
* Ids are immutable project-wide slugs, separate from db name and display name (ADR 0001, GLOSSARY). Layouts are separate files; positions are relative to the parent Group; sizes are derived, never stored (ADR 0001, 0006, 0009). Documented.
* Logical types (boolean, integer, decimal, float, string, binary, date, time, datetime, uuid, json, enum) with per-Dialect `native` overrides; Dialects: mssql, postgresql, mysql, mariadb, sqlite (GLOSSARY, ADR 0002, `kpdb init --dialect` values). Verified.
* Validation reports Diagnostics with stable codes (`KPxxxx`), file and line. `kpdb validate` on the demo prints `OK: no problems found`. Verified.
* CRLF files stay CRLF on write (ADR 0012). Documented, with tests (`crates/kpdb-core/tests/line_endings.rs`).
* Comments and key order in the TOML are preserved when edited (`guide.md`: "Keep comments and key order; they are part of the Project"; `toml_edit` is used by the core). Documented.

## 3. CLI: `kpdb` (verified from `kpdb --help` of the built binary)

| Command | What `--help` says it does |
| --- | --- |
| `init [--name] [--dialect ...]` | Create a Project; also writes `KPDB_GUIDE.md` (ran it: wrote `kpdb.toml` and `KPDB_GUIDE.md`) |
| `validate` | Check a Project and report Diagnostics |
| `list [--kind]`, `show <id>` | List Groups and Objects; show one Object, Group or Field (`table.field`) |
| `convert --to split\|single` | Convert storage in place (ran `--to split` on a copy of the demo: wrote one `group.toml` per Group) |
| `schema`, `migrate [--check]` | JSON Schema; format upgrade |
| `import <source>` | Import a Source as a Plan; `--check`, `--yes`, `--accept-rename(s)`, `--resolve`, `--take-source`, `--keep-project`, `--url`, `--run-sqlmigrate`, `--run-ef-tools` |
| `sync django`, `sync ef` | Three-way merge with the code of a Target; `--check`, `--yes`, `--prefer project\|code`, `--resolve KEY=project\|code`, `--allow-delete`, `--path` |
| `export ef`, `export django`, `export jsonschema` | Generate code or JSON Schema (`--out`) |
| `layout arrange` | Auto-arrange into a Layout (`--group`, `--keep-existing`, `--layout`, `--progress`) |

* Every command takes `-p/--project` (default `.`) and `--json` (except `schema`). With `--json` nothing is asked; Plans apply only with `--yes`. Exit codes: 0 ok, 1 errors found or Plan declined, 2 usage error (`guide.md`, Documented).
* Ran on a copy of `docs/preview/shop-project`: `export ef` wrote 201 files, `export django` wrote `core/models.py` (one app), `export jsonschema` wrote `schema.json`, `layout arrange` reported "Arranged 105 entries in Layout `default`". Verified. I did not run `import` or `sync` end to end (they need Source code or a database); their behaviour is covered by tests (`crates/kpdb-core/tests/import_*.rs`, `sync_core.rs`, `merge*.rs`, `crates/kpdb-cli/tests/golden/`), and CI runs the workspace tests on Linux, macOS and Windows.
* Import Source kinds routed in `crates/kpdb-cli/src/import_cmd.rs`: DDL (SQL files), `django`, EF (`kpdb_ef::KIND`), and live database via `crates/kpdb-cli/src/live.rs`. Live readers exist for PostgreSQL, MySQL/MariaDB, MSSQL and SQLite (`crates/kpdb-introspect/src/*_reader.rs`); they are read-only guarded (`readonly.rs`), batched and cancellable (`lib.rs` header). Test files for each exist (`import_postgres.rs`, `import_mysql.rs`, `import_mssql.rs`, `import_sqlite.rs`, `import_live.rs`); whether they hit real servers in CI was not checked, so "tested against real servers" is **Unverified**.
* Code import is static parsing (tree-sitter Python and C#); project code runs only with explicit opt-in flags (`--run-sqlmigrate`, `--run-ef-tools`) plus confirmation (ADR 0004, help text). Documented; help text verified.
* Sync ownership: each generated model, entity and field carries a `kpdb:<id>` marker comment so renames survive; Baselines live in `sync/<target>.sync.toml` (ADR 0003). Documented.
* Export is one-way and writes no migrations; it only reports db names that changed since the last export (`guide.md`). Documented.

Wrinkle: `kpdb sync ef --help` describes `--path` as "The Django project folder ... `django` Source" (copy-paste in the help text). In the GLOSSARY, Target lists Django, EF and json-schema; only Django and EF are *synced*, json-schema is export only.

## 4. Desktop app (read from `crates/kpdb-app/frontend/index.html`, `src/*.rs`, ci.yml)

Verified by code reading; I did not launch the GUI. CI builds it on all three OSes and runs a smoke test on Linux with a virtual display (`ci.yml`, "Smoke test").

* Open and new Project; undo/redo; save, with an Autosave switch (toolbar).
* Infinite canvas with pan/zoom, level of detail, virtualised drawing (`frontend/src/canvas/lod.ts`, `docs/perf-results.md`); Fit button.
* Nested, collapsible Groups; drag Tables and Groups, drop into Groups, add a Table or Group at a position, hide/collapse many (`move_nodes`, `drop_into_group`, `add_table_at`, `set_collapsed_many` commands in `shell.rs`).
* Gestures for foreign keys (`canvas/gestures/foreignKey.ts`), link tooltips and details (`linkTip.ts`, `link_details`), deletion with an impact preview (`impact`, `impact_many`).
* Inspector panel for Tables, Fields, constraints, enum values; comments edited as Markdown with Mermaid diagrams, sanitised with DOMPurify (`frontend/src/inspector`, `markdown/`). Mermaid works offline (`markdown/offline.test.ts`).
* Drill-down view as an alternative to the canvas (toolbar toggle, `drilldown/`).
* Auto-arrange for the whole Project or the selected Group, with progress and cancel (`arrange`, `cancel_arrange`; `kpdb-arrange`, ADR 0007: byte-identical on every OS, checked against golden files in CI).
* Problems panel with Diagnostics and error/warning badges (toolbar).
* Themes: system, dark, light (`theme.ts`, `ThemeName`); named saved Layouts with Group colours.
* Plans panel: import from a database, DDL or code and sync with Django or EF; shows a reviewable Plan, supports rename acceptance and conflict resolution (`plan_start`, `plan_view`, `plan_decide`, `plan_apply`, `resolve_conflicts`; toolbar tooltip "Import from a database, DDL or code; sync with Django or EF"). Connections editor with secrets in the OS keychain only (GLOSSARY, `connections.rs`; `keyring` with apple-native, windows-native and Secret Service backends in `Cargo.toml`).
* Safety nets: restore points before a Plan is applied, kept in the app data dir, with no restore button (the app advises using git) (`restore.rs`); crash-recovery snapshots offered after a crash (`recovery.rs`); external-change detection and reload (`watcher.rs`, `external/`); a save-overwriting prompt.
* Print: tiled pages with scope, paper, scale and theme options and a preview, handed to the system print dialog, which can save PDF (`print/dialog.ts` header). Ctrl+P per tooltip.
* Integrated terminal (xterm.js over `portable-pty`: ConPTY on Windows, openpty elsewhere) opening in the Project folder with `KPDB_PROJECT` set and `kpdb` on `PATH`; tabs and saved presets (`terminal.rs`, `app_terminal.rs`; tests in `crates/kpdb-app/tests/terminal*.rs`, which CI runs on all OSes). Toggle Ctrl+`.
* The watcher exists explicitly so edits by "a coding agent editing the TOML" show up live (`watcher.rs` header): reload when clean, keep the user's edits when dirty (`handle_disk_change`).
* Not found: any in-app feature that launches a specific AI agent. Presets are user-defined name+command pairs (KP1553 requires both); no Claude or Codex preset ships. Do not claim built-in agent integration beyond "terminal plus live reload".

## 5. AI-agent support

* `KPDB_GUIDE.md`: Verified. `kpdb init` writes it; the text comes from `crates/kpdb-core/src/guide.md`, stamped with a marker line and the Format version. `kpdb migrate` refreshes it only if it still starts with the marker, so a guide the user rewrote is left alone (`lifecycle.rs` `GUIDE_FILE`, `GUIDE_MARKER`; `tests/migrate.rs`). It documents the folder layout, Ids, the Layout file format, all commands, `--json`, exit codes, "edit the TOML directly and run `kpdb validate`", and that `x-` prefixed keys are preserved while other unknown keys warn.
* Agent-friendly storage: plain TOML, human-readable slug Ids, one directory per Group in split form so diffs and merges stay local, Layouts in separate files, a JSON Schema for the format (`kpdb schema`), `--json` on commands, Diagnostics with file and line. Verified (above). A fair README claim: "agents edit the TOML, `kpdb validate` checks it".
* `kpdb-project` skill: **not in this repository.** No `SKILL.md` is tracked (`git ls-files` finds none), no code or doc in the repo mentions it, and `.claude/` is git-ignored. It exists in the author's Claude environment (its listed description matches the guide), but it cannot be verified, versioned or linked from the README as things stand. Decision for the map: either add it to the repo (and say where) before the README mentions it, or describe only `KPDB_GUIDE.md`.
* `AGENTS.md` configures repo-development skills (issue tracker, triage labels, domain docs); it is contributor tooling, not a product feature.

## 6. Scale evidence (`docs/perf-results.md`; Documented, I did not rerun the 5,000-Table benchmark)

Synthetic Project: 5,000 Tables, 50,000 Fields (`kpdb-app` example `sample_project`; `kpdb-bench` for core budgets).

* Real webview, release build, macOS laptop, 2026-11-29: open to first draw 305-317 ms; redraw JS 0-3 ms at any zoom; pan median 0-1 ms; Table drag step 27-28 ms (36-37 steps/s); one-Table drag delta 311 bytes versus 1.7 MB full scene.
* Core: Open (single / split) 245 / 313 ms; `MoveObject` 12-13 ms; `BulkMoveObjects` (20 Tables) 25-35 ms; Resolve Layout 1.8-1.9 ms.
* CI gates (Ubuntu only): open under 2 s, ordinary commands under 75 ms, bulk 125 ms; auto-arrange of 5,000 Tables within 3 s (`ci.yml`).
* Caveats the file states itself, which the README must respect: measured **on macOS only**; Windows (WebView2) and Linux (WebKitGTK) smoothness is **unverified**; the cross-OS `webview-perf` job has never run; numbers are CPU/layout costs in a hidden window, not on-screen frames. Safe wording: "opens a 5,000-Table, 50,000-Field Project in about 0.3 s on a laptop (macOS, release build)". Do not say "smooth on all platforms". "From a handful of tables to thousands" (GLOSSARY header) is supported at 5,000 Tables.
* No measurement found for live-database import or sync at scale, nor for 10,000+ Tables.

## 7. The public-safe demo, `docs/preview/shop-project`

Verified: 100 Tables, 5 flat Groups (sales, inventory, billing, hr "People", support; **no nested Groups**), about 153 `foreign_keys` lines, 117 comment lines, no views or enums, and a `layouts/default.toml` with 105 entries. Table ids are generic (`t0000`...) with real db names (`customer`, `contact`, ...). `kpdb validate` passes. It carries no `KPDB_GUIDE.md`. Six PNGs in `docs/preview/` (dark/light overview, Group, hover tooltip); `docs/media/` does not exist yet. Nesting, collapsed Groups, views/enums and the guide file all need enriching if the shot list shows them; the Mermaid-in-comments feature needs a comment that contains one.

## 8. Doc inconsistencies found (fix or avoid quoting)

* ADR 0007 names the arrange crate `kpdb-layout` and mentions `libm`; the crate is `kpdb-arrange` with no dependencies (ADR 0011 says so).
* `plan.txt` at the repo root is the original issue text; ADR 0011 says what was built differs (smaller workspace, sqlx). Do not use it for README facts.
* `crates/kpdb-core/src/import/source.rs` errors with "only kind `ddl` can be imported so far" on the core path, but the CLI routes `django`, EF and live database before that path is reached (`import_cmd.rs`), so the user-visible capability is broader than that message suggests.
* `kpdb sync ef --help` `--path` text is the Django one (section 3).
* `README.md` is a one-line stub; `GLOSSARY.md` has the best current one-line description ("An application for visualizing and managing database schemas, from a handful of tables to thousands").

## 9. Prerequisites for a build-from-source section (for #60; from `ci.yml` and `package.json`)

Rust stable toolchain; Node 22 and `npm ci` in `crates/kpdb-app`; Linux needs WebKitGTK 4.1 (`libwebkit2gtk-4.1-dev`, `build-essential`, `libxdo-dev` and more, listed in `ci.yml`); the app is built with `npm run tauri -- build` from `crates/kpdb-app` (CI uses `--no-bundle`); the CLI with `cargo build --release -p kpdb-cli`. The `shell` feature (Tauri) is off by default so `cargo test --workspace` needs no webview libraries. Python and the .NET SDK are needed only for the opt-in `--run-sqlmigrate` and `--run-ef-tools` paths (help text). Windows prerequisites (WebView2, MSVC) are not stated in the repo; Tauri's own docs would be the source, not checked here.

## Summary for the map

* Safe to claim now: GUI canvas with nested Groups, inspector, auto-arrange, plans/import/sync UI, print, themes, integrated terminal with live reload; the `kpdb` CLI commands above; five Dialects; Django, EF and JSON Schema export; Django and EF three-way sync; live database, DDL, Django and EF import; TOML storage with a JSON Schema; `KPDB_GUIDE.md` written by `kpdb init`; 5,000-Table scale on macOS.
* Do not claim: installers or releases; cross-OS smoothness; a shipped `kpdb-project` skill; built-in agent launching; live-database import tested against real servers; anything from `mires-data-model`.
* Open decisions this raises: whether to add the `kpdb-project` skill to the repo; whether the demo needs nesting and views; whether to fix the `sync ef --help` text.
