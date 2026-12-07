<h1 align="center">KpDbPlanner</h1>

<p align="center"><strong>Database schemas as readable TOML you can see, edit and version.</strong></p>

<p align="center">
  <a href="https://github.com/BwKodex/KpDbPlanner/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/BwKodex/KpDbPlanner/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE.md"><img alt="MIT licence" src="https://img.shields.io/badge/licence-MIT-blue"></a>
  <img alt="Windows, macOS and Linux" src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/hero-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/media/hero-light.png">
    <img alt="KpDbPlanner showing a demo online-shop Project: nested Groups of Tables on the canvas" src="docs/media/hero-light.png">
  </picture>
</p>

KpDbPlanner is a cross-platform desktop app and a command-line tool, `kpdb`, for visualizing and managing database schemas, from a handful of Tables to thousands. A schema is stored as plain TOML files in a folder, a **Project**, so it diffs, merges and reviews like code. The app draws it on an infinite canvas and edits it. `kpdb` checks it, exports it and syncs it, and it gives AI agents a format they can edit safely.

The Tables in the pictures come from the demo Project in [`examples/shop-project`](examples/shop-project).

## Why KpDbPlanner

1. **Scale, with order.** A Project of 5,000 Tables and 50,000 Fields opens and draws in about 0.3 s on a laptop (measured on macOS; see [Status](#status-and-limitations)). Tables live in nested, collapsible **Groups**, so a big schema stays navigable.
2. **Plain text that works with git.** Every Project is TOML. Large Projects can be split into one folder per Group so diffs stay local, and the arrangement on the canvas (the **Layout**) is stored in separate files, so moving boxes never pollutes a schema diff.
3. **Real editing.** Tables, Fields, keys, constraints, enums, views and Markdown comments (with Mermaid diagrams) are edited in an inspector, with undo and redo and a Problems panel that shows every Diagnostic.
4. **Export, sync and import.** Export to Django models, EF Core, JSON Schema and DBML. Sync with Django and EF code, and import SQL DDL, code or a live database, always as a reviewable **Plan** first.
5. **Built for AI agents.** Every Project carries a **Guide** (`KPDB_GUIDE.md`), `kpdb validate` checks each edit with file and line, and an **Agent skill** can be saved into your repository.
6. **Cross-platform, themed, printable.** Windows, macOS and Linux, dark and light themes, and tiled printing with a preview.

## Quick tour

### 1. Scale: from 5,000 Tables to one Table

<img alt="Zooming from a 5,000-Table overview into a Group and then a Table" src="docs/media/tour-1-scale.gif">

The scale Project is generated, never committed: `examples/generate-scale-project.sh`.

### 2. Groups: nest, collapse, colour

<img alt="Collapsing and expanding nested Groups, dragging a Table into a Group" src="docs/media/tour-2-groups.gif">

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/group-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/media/group-light.png">
    <img alt="Close-up of a Group with readable Tables and foreign keys" src="docs/media/group-light.png">
  </picture>
</p>

### 3. Editing: inspector, Fields and foreign keys

<img alt="Adding a Field in the inspector and dragging a foreign key; the problems badge stays clean" src="docs/media/tour-3-editing.gif">

The inspector edits a Table and its Fields, constraints and comment:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/inspector-dark.png">
  <img alt="The inspector with a Table comment popup" src="docs/media/inspector-light.png">
</picture>

### 4. Auto-arrange: a tangled Group, tidy in one click

<img alt="Auto-arranging a tangled Group" src="docs/media/tour-4-arrange.gif">

The same is available from the command line: `kpdb layout arrange`.

### 5. Agents: any tool can edit the TOML

<img alt="Editing the TOML in the integrated terminal and running kpdb validate while the canvas updates live" src="docs/media/tour-5-agents.gif">

Any tool, including an AI agent, can edit the TOML. The app reloads the change live.

### 6. Export and themes

<img alt="Running an export, then switching between dark and light themes" src="docs/media/tour-6-export-themes.gif">

Printing shows a preview of the tiled pages before the system print dialog, which can also save a PDF:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/print-dark.png">
  <img alt="Print preview of tiled pages" src="docs/media/print-light.png">
</picture>

## Your schema as plain text

A Project is a folder. `kpdb.toml` is the manifest; Tables, Fields and the rest are TOML tables. Ids are readable slugs, separate from the database name and the display name:

```toml
[tables.order_status_history]
db_name = "order_status_history"
display_name = "Order Status History"
primary_key = ["id"]

[tables.order_status_history.fields.id]
type = "integer"
bits = 64
identity = true

[tables.order_status_history.fields.order_id]
type = "integer"
bits = 64

[tables.order_status_history.foreign_keys.fk_order_id]
fields = ["order_id"]
references = "sales_order"
on_delete = "cascade"
```

Fields use a small set of database-agnostic **logical types** (integer, string, decimal, uuid, ...), and a Field can carry a verbatim native type for one **Dialect** that wins when exporting for it. The Dialects are mssql, postgresql, mysql, mariadb and sqlite.

A Project is stored in one of two forms, and `kpdb convert` switches in place:

```text
single                    split (examples/shop-project)
kpdb.toml                 kpdb.toml            manifest and Group order
layouts/default.toml      sales/group.toml     a Group is a folder
                          sales/orders/group.toml
                          layouts/default.toml
```

In split form a Group is a directory and its location is membership, so two people editing different Groups rarely touch the same file. Comments and key order in your TOML are preserved when the app writes; files keep their line endings. `kpdb schema` prints the JSON Schema of the format, and the checked-in copy is [`schema/format-v1.schema.json`](schema/format-v1.schema.json).

The app and the CLI share one core. Check any Project from a shell (every command takes `-p` for the Project folder, default `.`):

```sh
kpdb validate -p examples/shop-project     # OK: no problems found
kpdb list -p examples/shop-project         # Groups and Objects
kpdb show sales_order -p examples/shop-project
```

## Works with AI agents

Agents do well on a Project because the schema is text they can read and edit, with a checker that tells them exactly what is wrong. KpDbPlanner does not launch or embed an agent; it makes your own agent's job easy.

- **Plain TOML.** An agent edits the files directly; there is no API to learn.
- **Readable Ids.** Objects are addressed by slugs such as `sales_order` or `sales_order.status`, not numbers.
- **Split storage.** One folder per Group keeps an agent's diff small and local.
- **JSON Schema.** `kpdb schema` describes every key.
- **Checkable.** `--json` output and Diagnostics with a code, file and line for every problem.

Every Project has a **Guide**, [`KPDB_GUIDE.md`](examples/shop-project/KPDB_GUIDE.md), written by `kpdb init` and refreshed by `kpdb migrate`. For agents that support skills there is an **Agent skill**, `kpdb-project`, which you save into your repository with the app (the toolbar button "Save agent skill to Project...") or the CLI:

```sh
kpdb skill install -p path/to/project
```

It writes the skill into the folder your agent reads skills from, by default `.agents/skills/` at the git root above the Project, and prints an instruction block to paste into your agent's instructions file. It never edits your own files, and a copy you edited is kept unless you pass `--force`. This repository's copy is in [`.agents/skills/kpdb-project`](.agents/skills/kpdb-project). For an agent without skill support, paste the block yourself:

```markdown
## KpDbPlanner Project

The database schema lives in `<path to the Project folder>` as TOML (`kpdb.toml`, Group folders with `group.toml`, `layouts/`).

- Schema work (tables, fields, keys, enums, views, groups, colours) goes through the `kpdb-project` skill.
- Format and commands: `<path>/KPDB_GUIDE.md`; exact keys: `kpdb schema`.
- Read an Object with `kpdb show <id>`, list with `kpdb list`, check every edit with `kpdb validate`.
```

The loop an agent follows (see [the instructions](docs/agents/kpdb-project-instructions.md)):

```sh
kpdb list -p <project>              # what is there
kpdb show <id> -p <project>         # read what you will touch
# edit the TOML
kpdb validate -p <project>          # fix every error by its file and line
# report the Ids changed and the validate result
```

Add `--json` for machine-readable output. The app's integrated terminal opens in your Project with `kpdb` on the `PATH`, and the app reloads edits made on disk; if you have unsaved edits it asks which side wins. No agent product is bundled or tested here: use whichever you like. Keep your Project in git, because that is the undo for agent edits (restore points exist only for import and sync Plans).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/toml-dark.png">
  <img alt="The TOML of a Group beside the canvas that draws it" src="docs/media/toml-light.png">
</picture>

## Export, sync and import

| Dialect or Target | Export | Sync | Import |
| --- | --- | --- | --- |
| Django (models) | `kpdb export django` | `kpdb sync django` | Django code |
| EF Core | `kpdb export ef` | `kpdb sync ef` | EF code |
| JSON Schema | `kpdb export jsonschema` | - | - |
| DBML | `kpdb export dbml` | - | - |
| SQL DDL | - | - | `kpdb import` |
| Live database | - | - | `kpdb import` with `--url` |

The five Dialects (mssql, postgresql, mysql, mariadb, sqlite) are what a Project's types are written for. Every export reads the Project and writes files:

```sh
kpdb export django -p examples/shop-project --out export/django
kpdb export dbml -p examples/shop-project --out export/dbml
```

Export is one-way and writes no migrations. Sync is a three-way merge between the Project and the code of a **Target**, using a **Baseline** (the last synced state) to tell which side changed. Sync and import both show a Plan, and nothing is written until you confirm it (`--check` shows the Plan only, `--yes` applies it):

```sh
kpdb sync django -p path/to/project --check
kpdb import <source> -p path/to/project --check
```

An import reads a **Source** named in the manifest. Code is parsed statically; your project's code is run only if you opt in with `--run-sqlmigrate` (Django) or `--run-ef-tools` (EF) and confirm. Connection secrets for live databases are kept in the operating system's keychain, never in a Project.

Import and sync are covered by automated tests, not yet by broad real-world use; see [Status](#status-and-limitations).

## Getting started

Releases are published on [GitHub Releases](https://github.com/BwKodex/KpDbPlanner/releases/latest). The builds are currently **unsigned**, so your system will ask before the first launch.

<details>
<summary><strong>Windows</strong></summary>

1. Download the latest installer for Windows from the [latest release](https://github.com/BwKodex/KpDbPlanner/releases/latest) (an `.exe` or `.msi` installer, depending on what the release offers).
2. Run it. If SmartScreen says "Windows protected your PC", choose "More info" and then "Run anyway". With Smart App Control turned on, Windows 11 can block unsigned apps outright with no per-app override; you would have to turn Smart App Control off.
3. Launch KpDbPlanner from the Start menu.

The app needs the WebView2 runtime, which Windows 10 and 11 normally include.

</details>

<details>
<summary><strong>macOS</strong></summary>

1. Download the latest disk image for macOS from the [latest release](https://github.com/BwKodex/KpDbPlanner/releases/latest) and drag KpDbPlanner to Applications.
2. The first launch is blocked because the app is unsigned. Open System Settings, then Privacy & Security, and choose "Open Anyway" for KpDbPlanner (or right-click the app and choose Open).
3. Launch KpDbPlanner.

</details>

<details>
<summary><strong>Linux</strong></summary>

1. Download the latest package for your distribution from the [latest release](https://github.com/BwKodex/KpDbPlanner/releases/latest) (a `.deb`, `.rpm` or AppImage, depending on what the release offers).
2. Install it with your package manager. An AppImage needs to be made executable first.
3. Launch KpDbPlanner from your application menu.

It needs webkit2gtk 4.1 and gtk3 (`libwebkit2gtk-4.1-0` and `libgtk-3-0` on Debian and Ubuntu). Stored connection secrets use the Secret Service (for example GNOME Keyring or KWallet).

</details>

`kpdb` is available in the app's integrated terminal (toolbar button, or the Ctrl+Backtick shortcut). For a standalone `kpdb`, build it from source (next section).

### Your first Project

1. Open `examples/shop-project` in the app (open it from a clone of this repository). It is a demo online shop with about 100 Tables in nested Groups.
2. Create your own Project in an empty folder, then check it:

```sh
kpdb init -p my-project --name my-project --dialect postgresql
kpdb validate -p my-project
```

`kpdb init` writes `kpdb.toml` and the Guide. Open the folder in the app, or edit the TOML directly.

## Build from source

You need Rust (stable) and, for the app, Node 22 plus the Tauri system libraries for your system. The CLI needs only Rust and a C compiler.

- **Windows:** Microsoft C++ Build Tools with the "Desktop development with C++" workload, and WebView2.
- **macOS:** Xcode, or `xcode-select --install`.
- **Debian and Ubuntu:** `sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev`

```sh
# the CLI: target/release/kpdb
cargo build --release -p kpdb-cli

# the desktop app: binary at target/release/kpdb-app
cd crates/kpdb-app
npm ci
npm run tauri -- build --no-bundle
```

Leave out `--no-bundle` to build installers as well. Run the tests with `cargo test --workspace`. CI builds the app on all three systems; see [`.github/workflows/ci.yml`](.github/workflows/ci.yml).

## Status and limitations

- **Version 0.1.** Expect rough edges.
- **Unsigned builds.** Windows and macOS warn on first launch (see [Getting started](#getting-started)).
- **Scale was measured on macOS only.** 5,000 Tables and 50,000 Fields open and draw in about 0.3 s in a release build on a laptop. Windows and Linux were not measured, so smoothness there is unverified ([`docs/perf-results.md`](docs/perf-results.md)).
- **Sync and import** are covered by automated tests, not by broad real-world use. Read the Plan before you confirm, especially for a live database.
- **Agents.** No integration with any agent product is claimed or tested. Keep the Project in git.
- **Not a database admin tool.** KpDbPlanner designs and documents schemas and keeps them in step with code; it does not run migrations on your database.

## Under the hood and contributing

- [`GLOSSARY.md`](GLOSSARY.md): the vocabulary (Project, Group, Table, Field, Dialect, Target, Guide, Agent skill).
- [`docs/adr/`](docs/adr): decision records, for example [the Project-wide slug Ids](docs/adr/0001-project-wide-slug-ids-and-separate-layout-files.md) and [split storage](docs/adr/0008-split-storage-is-directories-with-group-toml.md).
- [`KPDB_GUIDE.md`](examples/shop-project/KPDB_GUIDE.md): the format and commands, as every Project carries it.
- [`docs/perf-results.md`](docs/perf-results.md): what was measured and how to repeat it.
- [`docs/media/README.md`](docs/media/README.md): the images in this README.

The core, the CLI and the app are Rust (Tauri 2 with a TypeScript front end). Issues and pull requests are welcome. Before a pull request, run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`; CI runs the same, plus a check of this README:

```sh
cargo test -p kpdb-cli --test readme -- --include-ignored
```

KpDbPlanner is released under the [MIT licence](LICENSE.md).
