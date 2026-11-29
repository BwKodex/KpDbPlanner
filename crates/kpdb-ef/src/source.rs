//! From a `kind = "ef"` Source named in the manifest to a Plan: find the
//! C# files, read them statically, plan against the current Project (a
//! sync run: with no Baseline yet, every Object is new) and honour the Ids
//! `kpdb:` markers name.

use std::fs;
use std::path::{Path, PathBuf};

use kpdb_core::baseline::{self, Baseline};
use kpdb_core::command::{slugify, Session};
use kpdb_core::import::codes as import_codes;
use kpdb_core::import::model::QualName;
use kpdb_core::model::SourceConfig;
use kpdb_core::plan::{import as planner, Change, Decisions, NewBody, Plan};
use kpdb_core::{Diagnostic, Severity};

use crate::{read_marked, CsFile, EfRead};

/// The kind of Source this crate reads.
pub const KIND: &str = "ef";

pub(crate) fn bad(message: String) -> Vec<Diagnostic> {
    vec![Diagnostic {
        severity: Severity::Error,
        code: import_codes::BAD_SOURCE,
        message,
        file: None,
        line: None,
        id_path: None,
    }]
}

/// Folders never searched: build output, EF's generated migrations (they
/// hold a model snapshot, not the model), tooling.
const SKIPPED_DIRS: [&str; 6] = ["bin", "obj", "migrations", ".git", ".vs", "node_modules"];

/// Every `.cs` file at `path` (a file, or a folder searched recursively),
/// in path order.
fn cs_files(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    if path.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for e in fs::read_dir(dir)? {
            let p = e?.path();
            if p.is_dir() {
                let skip = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| SKIPPED_DIRS.contains(&n.to_lowercase().as_str()));
                if !skip {
                    walk(&p, out)?;
                }
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("cs")) {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(path, &mut out)?;
    out.sort();
    Ok(out)
}

/// The manifest entry of Source `name`, checked to be an EF Source.
pub(crate) fn config<'a>(
    session: &'a Session,
    name: &str,
) -> Result<&'a SourceConfig, Vec<Diagnostic>> {
    let project = session.project();
    let Some(cfg) = project.manifest.sources.get(name) else {
        return Err(bad(format!("no source named `{name}` in the manifest")));
    };
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(bad(format!(
            "source name `{name}` must use lowercase letters, digits, `_` and `-` (it names the Baseline file)"
        )));
    }
    if cfg.kind != KIND {
        return Err(bad(format!(
            "source `{name}` has kind `{}`, not `{KIND}`",
            cfg.kind
        )));
    }
    Ok(cfg)
}

/// The existing Baseline of the Source, or a warning when it is unreadable.
pub(crate) fn existing_baseline(
    session: &Session,
    name: &str,
    extra: &mut Vec<Diagnostic>,
) -> Option<Baseline> {
    let text = session.file_text(&baseline::path_for(name))?;
    match Baseline::parse(text) {
        Ok(b) => Some(b),
        Err(e) => {
            extra.push(Diagnostic {
                severity: Severity::Warning,
                code: import_codes::BAD_BASELINE,
                message: format!("Baseline of source `{name}` is unreadable ({e}); ignored"),
                file: Some(baseline::path_for(name)),
                line: None,
                id_path: None,
            });
            None
        }
    }
}

/// Plan the import of EF Source `name` into the Session's Project. Reads
/// the Source's `.cs` files (never runs them); writes nothing.
pub fn plan_source(session: &Session, name: &str) -> Result<Plan, Vec<Diagnostic>> {
    plan_source_with(session, name, &Decisions::default())
}

/// [`plan_source`] with the user's answers to an earlier round (accepted
/// renames, conflict resolutions), as for any re-import.
pub fn plan_source_with(
    session: &Session,
    name: &str,
    decisions: &Decisions,
) -> Result<Plan, Vec<Diagnostic>> {
    let cfg = config(session, name)?;
    let Some(rel) = &cfg.path else {
        return Err(bad(format!("source `{name}` has no `path`")));
    };
    let root = session.dir().join(rel);
    let paths =
        cs_files(&root).map_err(|e| bad(format!("source `{name}`: cannot read `{rel}`: {e}")))?;
    let mut files = Vec::new();
    for p in paths {
        let text = fs::read_to_string(&p).map_err(|e| {
            bad(format!(
                "source `{name}`: cannot read `{}`: {e}",
                p.display()
            ))
        })?;
        let shown = p
            .strip_prefix(session.dir())
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        files.push(CsFile { path: shown, text });
    }
    let mut extra = Vec::new();
    let existing = existing_baseline(session, name, &mut extra);
    let mut plan = plan_read(
        session,
        name,
        cfg,
        read_marked(&files),
        existing.as_ref(),
        decisions,
    );
    extra.append(&mut plan.diagnostics);
    plan.diagnostics = extra;
    Ok(plan)
}

/// Plan what the reader found. Ids named by `kpdb:` markers go in as hints
/// for new Objects; Field and foreign key Ids are applied to the Plan after.
/// Objects the code still has but this import cannot map (inheritance, ...)
/// are never removed, even though the reader no longer lists them.
pub(crate) fn plan_read(
    session: &Session,
    name: &str,
    cfg: &SourceConfig,
    ef: EfRead,
    existing: Option<&Baseline>,
    decisions: &Decisions,
) -> Plan {
    let mut decisions = decisions.clone();
    for m in &ef.marked {
        if ef.read.model.find(&m.name).is_some() && planner::passes_filters(cfg, &m.name) {
            decisions.id_hints.insert(m.name.clone(), m.id.clone());
        }
    }
    let mut plan = planner::plan_with(
        session.project(),
        name,
        cfg,
        ef.read,
        existing,
        &decisions,
    );
    if let Some(b) = existing {
        let mut kept = Vec::new();
        plan.changes.retain(|c| {
            let Change::RemoveObject { id } = c else {
                return true;
            };
            let unmapped = b
                .objects
                .get(id)
                .is_some_and(|o| ef.unmapped.contains(&o.name));
            if unmapped {
                kept.push(id.clone());
            }
            !unmapped
        });
        for id in kept {
            if let Some(o) = b.objects.get(&id) {
                plan.baseline.objects.insert(id.clone(), o.clone());
            }
            plan.diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: crate::codes::KEPT_UNMAPPED,
                message: format!(
                    "`{id}` is no longer imported because the code now uses a construct this import cannot map; it is kept as it is"
                ),
                file: None,
                line: None,
                id_path: Some(id),
            });
        }
    }
    apply_field_ids(&mut plan, &ef.fields, &ef.keys);
    plan
}

fn apply_field_ids(plan: &mut Plan, fields: &[crate::MarkedField], keys: &[crate::MarkedKey]) {
    // (object id, db names) of every table in the Plan
    for ci in 0..plan.changes.len() {
        let Change::AddObject(obj) = &plan.changes[ci] else {
            continue;
        };
        let NewBody::Table(_) = &obj.body else {
            continue;
        };
        let Some(src) = &obj.source else { continue };
        let qual = QualName {
            schema: src.schema.clone(),
            name: src.db_name.clone(),
        };
        let table_id = obj.id.clone();
        let mut renames: Vec<(String, String)> = Vec::new();
        if let Change::AddObject(obj) = &mut plan.changes[ci] {
            let NewBody::Table(t) = &mut obj.body else {
                continue;
            };
            for f in fields.iter().filter(|f| f.table == qual) {
                let Some(old) = t
                    .fields
                    .iter()
                    .find(|x| x.db_name == f.column)
                    .map(|x| x.id.clone())
                else {
                    continue;
                };
                if old == f.id || slugify(&f.id) != f.id || t.fields.iter().any(|x| x.id == f.id) {
                    continue;
                }
                for x in &mut t.fields {
                    if x.id == old {
                        x.id = f.id.clone();
                    }
                }
                let swap = |v: &mut Vec<String>| {
                    for x in v.iter_mut().filter(|x| **x == old) {
                        *x = f.id.clone();
                    }
                };
                swap(&mut t.primary_key);
                t.unique.iter_mut().for_each(|u| swap(&mut u.fields));
                t.indexes.iter_mut().for_each(|u| swap(&mut u.fields));
                t.foreign_keys.iter_mut().for_each(|u| swap(&mut u.fields));
                renames.push((old, f.id.clone()));
            }
            for k in keys.iter().filter(|k| k.table == qual) {
                let cols: Vec<String> = k
                    .columns
                    .iter()
                    .filter_map(|c| {
                        t.fields
                            .iter()
                            .find(|x| &x.db_name == c)
                            .map(|x| x.id.clone())
                    })
                    .collect();
                if slugify(&k.id) != k.id || t.foreign_keys.iter().any(|f| f.id == k.id) {
                    continue;
                }
                if let Some(fk) = t.foreign_keys.iter_mut().find(|f| f.fields == cols) {
                    fk.id = k.id.clone();
                }
            }
        }
        // foreign keys elsewhere that name the renamed fields
        for (old, new) in renames {
            for c in plan.changes.iter_mut() {
                let Change::AddObject(o) = c else { continue };
                let NewBody::Table(t) = &mut o.body else {
                    continue;
                };
                for fk in t
                    .foreign_keys
                    .iter_mut()
                    .filter(|f| f.references == table_id)
                {
                    for x in fk.references_fields.iter_mut().filter(|x| **x == old) {
                        *x = new.clone();
                    }
                }
            }
        }
    }
}
