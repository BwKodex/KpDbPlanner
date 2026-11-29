//! Semantic validation of a parsed Manifest.
//!
//! Structural problems are errors; unknown keys are warnings (`x-` keys are
//! reserved and never reported).

use std::collections::HashSet;

use crate::diagnostic::{code, Diagnostic, Severity};
use crate::model::{Extra, Group, Manifest, LOGICAL_TYPES};
use crate::project::Locator;

/// Ids are slugs: lowercase letters, digits, `_` and `-`, starting with a
/// letter or digit. (No `.`: dots separate the segments of an Id path.)
pub fn is_valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

struct Ctx<'a> {
    loc: &'a Locator<'a>,
    out: Vec<Diagnostic>,
}

impl Ctx<'_> {
    fn error(&mut self, code: &'static str, msg: String, toml: &[&str], id: &str) {
        let d = self
            .loc
            .diag(Severity::Error, code, msg, toml, Some(id.to_string()));
        self.out.push(d);
    }

    fn check_id(&mut self, id: &str, toml: &[&str]) {
        if !is_valid_id(id) {
            self.error(
                code::INVALID_ID,
                format!(
                    "`{id}` is not a valid Id (use lowercase letters, digits, `_` and `-`, starting with a letter or digit)"
                ),
                toml,
                id,
            );
        }
    }

    fn unknown_keys(&mut self, extra: &Extra, toml: &[&str], id: &str) {
        for key in extra.keys().filter(|k| !k.starts_with("x-")) {
            let mut path = toml.to_vec();
            path.push(key);
            let d = self.loc.diag(
                Severity::Warning,
                code::UNKNOWN_KEY,
                format!("unknown key `{key}`"),
                &path,
                Some(id.to_string()),
            );
            self.out.push(d);
        }
    }
}

pub(crate) fn validate(m: &Manifest, loc: &Locator) -> Vec<Diagnostic> {
    let mut cx = Ctx {
        loc,
        out: Vec::new(),
    };
    cx.unknown_keys(&m.extra, &[], "");

    let mut group_ids = HashSet::new();
    let mut toml_path = vec!["groups"];
    walk_groups(&mut cx, &m.groups, &mut toml_path, &mut group_ids);

    for (tid, table) in &m.tables {
        let t = ["tables", tid.as_str()];
        cx.check_id(tid, &t);
        if let Some(g) = &table.group {
            if !group_ids.contains(g.as_str()) {
                cx.error(
                    code::UNKNOWN_GROUP,
                    format!("table `{tid}` is in group `{g}`, which does not exist"),
                    &["tables", tid, "group"],
                    tid,
                );
            }
        }
        for pk in &table.primary_key {
            if !table.fields.contains_key(pk) {
                cx.error(
                    code::UNKNOWN_KEY_FIELD,
                    format!("primary key names field `{pk}`, which `{tid}` does not have"),
                    &["tables", tid, "primary_key"],
                    tid,
                );
            }
        }
        cx.unknown_keys(&table.extra, &t, tid);

        for (fid, field) in &table.fields {
            let path = format!("{tid}.{fid}");
            cx.check_id(fid, &["tables", tid, "fields", fid]);
            if !LOGICAL_TYPES.contains(&field.ty.as_str()) {
                cx.error(
                    code::UNKNOWN_TYPE,
                    format!("unknown logical type `{}`", field.ty),
                    &["tables", tid, "fields", fid, "type"],
                    &path,
                );
            }
            cx.unknown_keys(&field.extra, &["tables", tid, "fields", fid], &path);
        }

        for (kid, fk) in &table.foreign_keys {
            let path = format!("{tid}.{kid}");
            let base = ["tables", tid.as_str(), "foreign_keys", kid.as_str()];
            for f in &fk.fields {
                if !table.fields.contains_key(f) {
                    let mut p = base.to_vec();
                    p.push("fields");
                    cx.error(
                        code::UNKNOWN_KEY_FIELD,
                        format!(
                            "foreign key `{kid}` names field `{f}`, which `{tid}` does not have"
                        ),
                        &p,
                        &path,
                    );
                }
            }
            let mut p = base.to_vec();
            p.push("references");
            match m.tables.get(&fk.references) {
                None => cx.error(
                    code::UNKNOWN_FK_TARGET,
                    format!(
                        "foreign key `{kid}` references table `{}`, which does not exist",
                        fk.references
                    ),
                    &p,
                    &path,
                ),
                Some(target) => {
                    for f in &fk.references_fields {
                        if !target.fields.contains_key(f) {
                            p.pop();
                            p.push("references_fields");
                            cx.error(
                                code::UNKNOWN_KEY_FIELD,
                                format!(
                                    "foreign key `{kid}` references field `{f}`, which `{}` does not have",
                                    fk.references
                                ),
                                &p,
                                &path,
                            );
                        }
                    }
                }
            }
            cx.unknown_keys(&fk.extra, &base, &path);
        }
    }
    cx.out
}

fn walk_groups<'a>(
    cx: &mut Ctx,
    groups: &'a indexmap::IndexMap<String, Group>,
    toml_path: &mut Vec<&'a str>,
    seen: &mut HashSet<&'a str>,
) {
    for (gid, g) in groups {
        toml_path.push(gid);
        cx.check_id(gid, toml_path);
        if !seen.insert(gid) {
            cx.error(
                code::DUPLICATE_GROUP_ID,
                format!("group Id `{gid}` is used more than once"),
                toml_path,
                gid,
            );
        }
        cx.unknown_keys(&g.extra, toml_path, gid);
        toml_path.push("groups");
        walk_groups(cx, &g.groups, toml_path, seen);
        toml_path.pop();
        toml_path.pop();
    }
}
