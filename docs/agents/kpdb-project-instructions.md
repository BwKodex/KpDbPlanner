# Instruction block for repos that hold a KpDbPlanner Project

Paste this block into the `AGENTS.md` or `CLAUDE.md` of a repo that contains a KpDbPlanner Project (a folder with `kpdb.toml`). Save the skill into the repo with `kpdb skill install` (it writes `.agents/skills/kpdb-project/`; this repo's own copy is committed there and kept in sync with the embedded one by a test), or copy that folder by hand, so the skill is available.

```markdown
## KpDbPlanner Project

The database schema lives in `<path to the Project folder>` as TOML (`kpdb.toml`, Group folders with `group.toml`, `layouts/`).

- Schema work (tables, fields, keys, enums, views, groups, colours) goes through the `kpdb-project` skill.
- Format and commands: `<path>/KPDB_GUIDE.md`; exact keys: `kpdb schema`.
- Read an Object with `kpdb show <id>`, list with `kpdb list`, check every edit with `kpdb validate`.
```
