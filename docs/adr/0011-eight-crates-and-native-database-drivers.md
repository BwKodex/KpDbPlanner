# The workspace is eight crates, and live databases are read through native drivers, not sqlx

The original plan text (the issue text this project started from) described a smaller workspace and sqlx for live databases. What was built differs, and this record states what is true so the next reader does not trust the old text. Everything below is checked against the `Cargo.toml` files and `//!` comments of the crates and the commit history; where the reason for a choice is not written down anywhere, it says so.

## The crates

| Crate | What it holds | Evidence for the boundary |
| --- | --- | --- |
| `kpdb-core` | The Project model, validation, the TOML store, commands and Sessions (undo), export (Django, EF, JSON Schema), import and the Plan (including the three-way merge), sync commit, Baselines, Layouts, and the glue to auto-arrange | `lib.rs`: does no network or UI work (its `//!` line "depends on nothing of ours" is out of date: it depends on `kpdb-arrange`). Import, merge, plan, sync and export are modules here, not crates of their own |
| `kpdb-arrange` | Auto-arrange (ADR 0007) | `Cargo.toml`: no dependencies on purpose, the arrangement is integer maths so its output is byte-identical on every platform |
| `kpdb-introspect` | Live database readers, the read-only SQL guard, connection wiring | `lib.rs`: "heavy driver dependencies live in this crate so `kpdb-core` stays light" |
| `kpdb-ef` | EF Core code import and sync (tree-sitter C#), the opt-in `dotnet ef` path | `lib.rs`: kept out of `kpdb-core` so the core stays free of the tree-sitter dependency |
| `kpdb-sync-django` | Django code import and sync (tree-sitter Python), the opt-in `manage.py sqlmigrate` path | Same reasoning as `kpdb-ef`; ADR 0004 for static parsing |
| `kpdb-cli` | The `kpdb` binary: validate, list, show, convert, init, schema, migrate, import, layout, sync, export | Headless use is a goal of ADR 0005 |
| `kpdb-app` | The command layer behind the UI (no Tauri dependency, so it is tested everywhere), the Tauri shell behind the `shell` feature, and the TypeScript frontend | `lib.rs` and ADR 0005 |
| `kpdb-bench` | Synthetic large Projects and the core performance gates | `Cargo.toml`: dev tooling, not shipped |

Differences from earlier records: ADR 0007 calls the auto-arrange crate `kpdb-layout` and mentions the `libm` crate; the crate is `kpdb-arrange`, and it has no dependencies at all (integer maths). Import, merge, plan, sync and export are inside `kpdb-core`, which is why the Plan and the three-way merge (ADR 0003) are shared by the CLI, the app and both code targets.

The dependency direction is one way: `kpdb-arrange` depends on nothing; `kpdb-core` depends on `kpdb-arrange` only; `kpdb-introspect`, `kpdb-ef` and `kpdb-sync-django` depend on `kpdb-core`; `kpdb-cli` and `kpdb-app` depend on those (`kpdb-app` uses `kpdb-bench` only in its tests).

## The database drivers

Live introspection uses one native driver per Dialect, all in `kpdb-introspect`:

| Dialect | Driver |
| --- | --- |
| postgresql | `postgres` 0.19 (blocking), with `postgres-native-tls` and `native-tls` |
| mysql, mariadb | `mysql` 28, default features off, `minimal` and `native-tls` |
| sqlite | `rusqlite` 0.37 with the `bundled` feature |
| mssql | `tiberius` 0.13, default features off, `tds73` and `native-tls` |

sqlx is not used anywhere in the workspace. The readers are synchronous and share one interface, `CatalogReader`, with batching, progress and cancellation (`lib.rs`). The first reader (PostgreSQL) was committed as "read-only repeatable-read transaction", which fits the three-layer read-only design in `readonly.rs`: the statement guard, then a connection that refuses writes.

Why these drivers and not sqlx: rationale not recorded. The commit history shows the drivers arriving one reader at a time (PostgreSQL, SQLite, MySQL, MariaDB, then MSSQL) and nothing that compares them with sqlx. The choice of `native-tls` for the three network drivers is likewise not explained. The secrets for these connections are kept in the OS keychain through the `keyring` crate in `kpdb-app` (`connections.rs`), never in a Project.

## Consequences

New dialects mean a new reader in `kpdb-introspect` plus a variant of `readonly::Dialect`. Anything that parses code (tree-sitter) or talks to a network stays out of `kpdb-core`; `cargo test -p kpdb-core` builds without those dependencies.
