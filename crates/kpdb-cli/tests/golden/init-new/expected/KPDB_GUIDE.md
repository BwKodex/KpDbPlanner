<!-- kpdb-agent-guide: written by `kpdb init`, refreshed by `kpdb migrate`; delete this line to keep your own edits -->
# Working with this KpDbPlanner Project

This folder is a KpDbPlanner Project: a database schema stored as TOML.

Format: `format_version = 1` (see `kpdb.toml`). A kpdb build that only
knows older versions refuses to open this Project; `kpdb migrate` upgrades
a Project written by an older kpdb and refreshes this guide.

## Layout of the folder

- `kpdb.toml` is the manifest. It holds `format_version`, `generator`, the
  Project `name`, the target `dialects`, the Groups and Objects, the
  `[sources.<name>]` a Project imports from and the `[targets.*]` settings.
- Objects live in `[tables.<id>]`, `[views.<id>]`, `[procedures.<id>]`,
  `[triggers.<id>]`, `[sequences.<id>]` and `[enums.<id>]`. The `<id>` is an
  immutable slug: lowercase letters, digits and `_`. Never change an Id.
- Fields of a Table are `[tables.<id>.fields.<field_id>]` with a Logical
  `type` (boolean, integer, decimal, float, string, binary, date, time,
  datetime, uuid, json, enum). Fields are NOT NULL unless `nullable = true`.
- Groups are `[groups.<id>]` (nestable through `[groups.<id>.groups.<id>]`);
  an Object joins a Group with `group = "<id>"`.
- A split Project keeps one directory per Group, each with a `group.toml`.
  Directory location is Group membership.
- `layouts/` holds Layout files (see below). `sync/` holds Baselines
  (`<source>.baseline.toml`, `<target>.sync.toml`); kpdb writes them, do not
  edit them by hand.
- Keys starting with `x-` are yours and are left alone; other unknown keys
  produce warnings.

## Layouts

A Layout is a named, saved arrangement of the diagram: one file
`layouts/<name>.toml`, where `<name>` is a lowercase slug (letters, digits,
`_`, `-`; not starting with `-` or `_`). `default_layout = "<name>"` in the
manifest picks the default one. A Layout file looks like this:

```toml
format_version = 1

[entries.invoice]
parent = "billing"   # the Group x and y are relative to; "" is the root
x = 16
y = 40
hidden = true        # optional
collapsed = true     # optional
color = "teal"       # optional colour override
```

Entries are keyed by Id. `x` and `y` are whole numbers, relative to the
parent Group, on a grid of 8. Sizes are never stored: they are derived.
Objects without an entry are placed automatically and nothing is written for
them. A Layout that does not parse falls back to automatic placement with a
Diagnostic.

## Commands

- `kpdb validate` checks the Project and reports Diagnostics with file and line.
- `kpdb list` and `kpdb show <id>` read it (`<table>.<field>` shows a Field).
- `kpdb schema` prints the JSON Schema of the file format.
- `kpdb migrate --check` shows pending format upgrades; `kpdb migrate` applies
  them (and refreshes this guide).
- `kpdb convert --to split|single` changes the storage in place.
- `kpdb export ef`, `kpdb export django` and `kpdb export jsonschema`
  (each with `--out <folder>`) generate code or JSON Schema from the Project.
  Re-running writes only the files that changed, and the EF and Django
  exports report db names that changed since the last export ("renamed: old
  to new"); no migration is written.
- `kpdb import <source>` reads a Source named in `[sources.<name>]` (SQL DDL
  files, Django or EF code, or a live database), shows a Plan and applies it
  after confirmation. `--check` writes nothing, `--yes` skips the question.
- `kpdb sync django` and `kpdb sync ef` three-way merge the Project with the code of a
  Target, using the Baseline in `sync/`. It shows a Plan first: `--check`
  writes nothing, `--yes` applies, `--prefer project|code` or
  `--resolve <key>=project|code` settles conflicts, `--allow-delete` carries
  deletions over.
- `kpdb layout arrange [--layout <name>] [--group <id>] [--keep-existing]`
  places Tables and Groups automatically and writes the positions to a Layout.

- `kpdb skill install [--destination <skills folder>] [--force]` saves the
  Agent skill (how an agent edits a Project) into the repository, by default
  in `.agents/skills/kpdb-project/` at the repository root, and prints an
  instruction block to paste into your agent's instructions file. It never
  edits your own files, and keeps a copy you edited (no marker line) unless
  `--force`. The app has the same command, "Save agent skill to Project...".

Commands that take `-p/--project` default to the current folder.

## Machine-readable output and exit codes

Add `--json` to a command for machine-readable output; with `--json`, nothing
is ever asked: `import` and `sync` apply a Plan only when `--yes` is given.

Exit codes: 0 means ok, 1 means the command found errors (Diagnostics of
severity error, a declined or refused Plan), 2 means a usage error (bad
arguments). Warnings do not change the exit code.

Edit the TOML directly and run `kpdb validate` afterwards. Keep comments and
key order; they are part of the Project.
