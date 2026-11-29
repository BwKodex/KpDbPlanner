# Working with this KpDbPlanner Project

This folder is a KpDbPlanner Project: a database schema stored as TOML.

Format: `format_version = 1` (see `kpdb.toml`). A kpdb build that only
knows older versions refuses to open this Project; `kpdb migrate` upgrades
a Project written by an older kpdb.

## Layout

- `kpdb.toml` is the manifest. It holds `format_version`, `generator`, the
Project `name`, the target `dialects`, and the Groups and Objects.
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
- Keys starting with `x-` are yours and are left alone; other unknown keys
produce warnings.

## Commands

- `kpdb validate` checks the Project and reports Diagnostics with file and line.
- `kpdb list` and `kpdb show <id>` read it.
- `kpdb schema` prints the JSON Schema of the file format.
- `kpdb migrate --check` shows pending format upgrades; `kpdb migrate` applies them.

Edit the TOML directly and run `kpdb validate` afterwards. Keep comments and
key order; they are part of the Project.
