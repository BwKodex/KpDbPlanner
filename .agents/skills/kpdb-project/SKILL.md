---
# kpdb-agent-skill: saved by `kpdb skill install`, updated by running it again; delete this line to keep your own edits
name: kpdb-project
description: Create or update data in a KpDbPlanner Project (`kpdb.toml`, `group.toml`, `layouts/`) - tables, fields, keys, constraints, enums, views, groups, colours, positions. Use when a folder holds `kpdb.toml` or `KPDB_GUIDE.md`, or the task names a KpDbPlanner Project, its schema or its diagram.
---

# Editing a KpDbPlanner Project

A Project is a database schema stored as TOML. Edit the TOML directly; `kpdb` is the checker and the reader.

## Steps

1. **Orient.** Read `KPDB_GUIDE.md` in the Project folder (the format, written by `kpdb`), then run `kpdb list` for the Groups and Objects. Storage is split when Group folders with a `group.toml` exist, else everything is in `kpdb.toml`.
2. **Read before writing.** `kpdb show <id>` (`<table>.<field>` for a Field) gives the current state of whatever you will touch. Reuse the Project's own naming: copy the `db_name`, Id and `display_name` style of its neighbours.
3. **Edit** the file that holds the Object: its Group's `group.toml` when split, else `kpdb.toml`. Look up the syntax in [reference.md](reference.md) (field attributes, constraints, enums, views, triggers, Groups, Layouts).
4. **Validate.** Run `kpdb validate`. Done means `OK: no problems found`, or only warnings you can explain. Fix errors by their code and `file:line`, then validate again.
5. **Report** the Ids you added or changed and the validate result.

## Rules that prevent the usual mistakes

- **Ids are immutable slugs** (lowercase letters, digits, `_`). Choose the Id once; set `db_name` and `display_name` for everything else. An Id is unique across all Objects of the Project.
- **A table's own keys come before its sub-tables.** In TOML, a key written after `[tables.x.fields.id]` or `[tables.x.foreign_keys.fk]` belongs to that sub-table. Put `db_name`, `display_name`, `comment`, `primary_key` directly under `[tables.x]`; the same holds for a Group's keys in `group.toml` (top of the file).
- **A Field is NOT NULL** unless `nullable = true`.
- **A foreign key** needs the referenced Table to have a `primary_key` (or `references_fields`) with the same number of columns.
- **Membership is the Group.** `group = "<id>"` in `kpdb.toml`; in a split Project the folder is the membership, so move an Object by moving its section to another `group.toml`.
- **Colours and positions are not schema.** A Group's colour is `color` in its own table; a Table's colour, any text colour and all `x`/`y` positions live in `layouts/<name>.toml`. Leave positions to `kpdb layout arrange` unless asked.
- **Keep comments and key order**; they belong to the Project. Prefix your own extra keys with `x-`.
- **Leave `sync/` to `kpdb`.** It writes the baselines.
- **The desktop app may be open.** It reloads files you save; if it has unsaved edits, it asks the user which side wins.

## Larger jobs

- Many objects from an existing database or code: `kpdb import <source> --check` shows the Plan; `--yes` applies it.
- Keep a Django or EF codebase in step: `kpdb sync django|ef --check`, then `--yes`.
- Schema output: `kpdb export ef|django|jsonschema|dbml --out <folder>`.
- Exact structure of every key: `kpdb schema`.
