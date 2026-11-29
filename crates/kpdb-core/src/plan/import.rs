//! Planning an import: turn what a dialect reader found ([`ReadResult`])
//! into a [`Plan`] against the current Project. Knows the Project's rules
//! (Ids, Groups, what a Field can hold) and nothing about SQL.
//!
//! Rules (ADR 0004 and the spec):
//! * an Object's Id is the lowercase snake slug of its db name; it is
//!   prefixed with the slug of its schema only when the plain Id collides,
//!   either within the import or with an Id the Project already uses;
//! * each database schema becomes a top-level Group (an existing top-level
//!   Group with that Id is reused); an Object without a schema goes to the
//!   root;
//! * every Object records its `source` (Source name, dialect, schema, db
//!   name);
//! * include and exclude filters of the Source limit what is imported.

use std::collections::{BTreeMap, BTreeSet};

use crate::baseline::Baseline;
use crate::command::slugify;
use crate::diagnostic::{Diagnostic, Severity};
use crate::import::model::*;
use crate::import::ReadResult;
use crate::import::{codes, merge_codes};
use crate::merge::{merge_object, state_of, Action};
use crate::model::{Literal, SourceConfig};
use crate::project::Project;

use super::*;

/// Whether `pattern` matches (case-insensitive; `*` any run, `?` one char).
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|i| go(rest, &t[i..])),
            Some(('?', rest)) => !t.is_empty() && go(rest, &t[1..]),
            Some((c, rest)) => t.first() == Some(c) && go(rest, &t[1..]),
        }
    }
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    go(&p, &t)
}

/// Whether the Source's filters let `name` through.
pub fn passes_filters(cfg: &SourceConfig, name: &QualName) -> bool {
    let hit = |p: &String| {
        if p.contains('.') {
            glob_matches(p, &name.display())
        } else {
            glob_matches(p, &name.name)
        }
    };
    (cfg.include.is_empty() || cfg.include.iter().any(hit)) && !cfg.exclude.iter().any(hit)
}

fn warn(code: &'static str, message: String, id_path: Option<String>) -> Diagnostic {
    Diagnostic {
        severity: Severity::Warning,
        code,
        message,
        file: None,
        line: None,
        id_path,
    }
}

/// Ids in use: Objects and Groups share one namespace.
fn taken_ids(project: &Project) -> BTreeSet<String> {
    fn groups(g: &indexmap::IndexMap<String, crate::model::Group>, out: &mut BTreeSet<String>) {
        for (id, g) in g {
            out.insert(id.clone());
            groups(&g.groups, out);
        }
    }
    let mut out: BTreeSet<String> = project
        .manifest
        .objects()
        .into_iter()
        .map(|(i, _)| i.to_string())
        .collect();
    groups(&project.manifest.groups, &mut out);
    out
}

fn unique(taken: &BTreeSet<String>, base: &str) -> String {
    let mut id = base.to_string();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}_{n}");
        n += 1;
    }
    id
}

fn kind_rank(b: &ObjectBody) -> u8 {
    match b {
        ObjectBody::Enum { .. } => 0,
        ObjectBody::Sequence { .. } => 1,
        ObjectBody::Table(_) => 2,
        ObjectBody::View(_) => 3,
    }
}

/// Build the Plan that imports `read` as Source `source` into `project`.
/// `baseline` is the Source's existing Baseline, if any. Same as
/// [`plan_with`] with no decisions: renames are only suggested and
/// conflicts only reported.
pub fn plan(
    project: &Project,
    source: &str,
    cfg: &SourceConfig,
    read: ReadResult,
    baseline: Option<&Baseline>,
) -> Plan {
    plan_with(project, source, cfg, read, baseline, &Decisions::default())
}

fn new_object(
    cx: &mut Cx<'_>,
    id: &str,
    o: &SourceObject,
    group: Option<String>,
    source: Option<SourceRef>,
) -> NewObject {
    let body = cx.body(id, o);
    NewObject {
        id: id.to_string(),
        kind: o.body.kind_name().to_string(),
        group,
        db_name: o.name.name.clone(),
        comment: o.comment.clone(),
        source,
        body,
    }
}

/// Plan an import or re-import. With no Baseline and an empty Project this
/// adds everything. Otherwise it is a three-way merge per Object
/// ([`crate::merge`]): the Source's changes since the Baseline are applied
/// unless the Project changed the same attribute, which is a conflict; what
/// only the Project holds (display names, Groups, Layouts, ...) is never
/// looked at. `decisions` carry accepted renames and conflict resolutions
/// from an earlier round.
pub fn plan_with(
    project: &Project,
    source: &str,
    cfg: &SourceConfig,
    read: ReadResult,
    baseline: Option<&Baseline>,
    decisions: &Decisions,
) -> Plan {
    let mut diagnostics = read.diagnostics;
    let dialect = cfg.dialect.as_str();
    let empty = Baseline::new(source, &cfg.dialect);
    let base = baseline.unwrap_or(&empty);
    let mut next = base.clone();
    next.dialect = cfg.dialect.clone();

    let src: Vec<SourceObject> = read
        .model
        .objects
        .into_iter()
        .filter(|o| passes_filters(cfg, &o.name))
        .collect();
    // Objects outside the filters are left alone, Baseline entry included.
    let base_objs: BTreeMap<String, &SourceObject> = base
        .objects
        .iter()
        .filter(|(_, o)| passes_filters(cfg, &o.name))
        .map(|(id, o)| (id.clone(), o))
        .collect();
    let in_project = |id: &str| reimport::group_of_object(project, id).is_some();

    // Which Id each Source Object has: by Baseline, else by the `source`
    // the Project recorded.
    let refs = reimport::project_refs(project, source);
    let base_name: BTreeMap<&QualName, &String> =
        base_objs.iter().map(|(id, o)| (&o.name, id)).collect();
    let mut matched: Vec<Option<String>> = vec![None; src.len()];
    let mut claimed: BTreeSet<String> = BTreeSet::new();
    for (i, o) in src.iter().enumerate() {
        let kind = o.body.kind_name();
        let id = match base_name.get(&o.name) {
            Some(id) if base_objs[*id].body.kind_name() == kind => Some((*id).clone()),
            _ => refs
                .get(&o.name)
                .filter(|(id, k)| *k == kind && !base.objects.contains_key(id))
                .map(|(id, _)| id.clone()),
        };
        if let Some(id) = id {
            if claimed.insert(id.clone()) {
                matched[i] = Some(id);
            }
        }
    }

    // Accepted renames pair a removed Object with a new one.
    let mut rename_of: BTreeMap<String, usize> = BTreeMap::new();
    for (id, to) in &decisions.renames {
        let idx = src.iter().position(|o| &o.name == to);
        let ok = match (base_objs.get(id), idx) {
            (Some(b), Some(i)) => {
                !claimed.contains(id)
                    && matched[i].is_none()
                    && in_project(id)
                    && b.body.kind_name() == src[i].body.kind_name()
            }
            _ => false,
        };
        match (ok, idx) {
            (true, Some(i)) => {
                matched[i] = Some(id.clone());
                claimed.insert(id.clone());
                rename_of.insert(id.clone(), i);
            }
            _ => diagnostics.push(warn(
                merge_codes::BAD_DECISION,
                format!(
                    "cannot accept the rename of `{id}` to `{}`: it is not a removed Object paired with a new one of the same kind",
                    to.display()
                ),
                Some(id.clone()),
            )),
        }
    }

    // Suggestions: removed Objects against new ones that look alike.
    let removed: Vec<&String> = base_objs
        .keys()
        .filter(|id| !claimed.contains(*id) && in_project(id))
        .collect();
    let new_idx: Vec<usize> = (0..src.len()).filter(|i| matched[*i].is_none()).collect();
    let mut scored: Vec<(u32, &String, usize)> = Vec::new();
    for id in &removed {
        for &i in &new_idx {
            let (b, s) = (base_objs[*id], &src[i]);
            if b.body.kind_name() == s.body.kind_name() {
                let score = reimport::similarity(b, s);
                if score >= reimport::MIN_SIMILARITY {
                    scored.push((score, id, i));
                }
            }
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)).then(a.2.cmp(&b.2)));
    let mut renames: Vec<RenameSuggestion> = Vec::new();
    let (mut used_ids, mut used_idx) = (BTreeSet::new(), BTreeSet::new());
    for (score, id, i) in scored {
        if used_ids.insert(id) && used_idx.insert(i) {
            let sug = RenameSuggestion {
                id: id.clone(),
                from: base_objs[id].name.clone(),
                to: src[i].name.clone(),
                similarity: score,
            };
            diagnostics.push(warn(
                merge_codes::RENAME_SUGGESTED,
                format!(
                    "`{id}` ({}) is gone and `{}` is new: probably a rename ({score}% alike)",
                    sug.from.display(),
                    sug.to.display()
                ),
                Some(id.clone()),
            ));
            renames.push(sug);
        }
    }
    renames.sort_by(|a, b| a.id.cmp(&b.id));

    // Ids: known ones, then new ones (as in a first import).
    let mut taken = taken_ids(project);
    taken.extend(base.objects.keys().cloned());
    let mut ids: BTreeMap<QualName, String> = BTreeMap::new();
    for (id, o) in &base_objs {
        ids.insert(o.name.clone(), id.clone());
    }
    for (i, o) in src.iter().enumerate() {
        if let Some(id) = &matched[i] {
            ids.insert(o.name.clone(), id.clone());
        }
    }
    let mut adds: Vec<usize> = new_idx.clone();
    adds.sort_by_key(|i| kind_rank(&src[*i].body)); // stable: file order within a kind
    let mut plain: BTreeMap<String, usize> = BTreeMap::new();
    for &i in &adds {
        *plain.entry(slugify(&src[i].name.name)).or_default() += 1;
    }
    for &i in &adds {
        let o = &src[i];
        let base_id = slugify(&o.name.name);
        let prefixed = || {
            o.name
                .schema
                .as_deref()
                .map(|s| format!("{}_{base_id}", slugify(s)))
        };
        let hint = decisions
            .id_hints
            .get(&o.name)
            .filter(|h| !taken.contains(*h))
            .cloned();
        let id = if let Some(h) = hint {
            h
        } else if plain[&base_id] > 1 || taken.contains(&base_id) {
            unique(&taken, &prefixed().unwrap_or_else(|| base_id.clone()))
        } else {
            base_id
        };
        taken.insert(id.clone());
        ids.insert(o.name.clone(), id);
    }

    // Field Ids stay what the Project has.
    let table_of = |o: &SourceObject| match &o.body {
        ObjectBody::Table(t) => Some(t.clone()),
        _ => None,
    };
    let mut src_fids = BTreeMap::new();
    for (i, o) in src.iter().enumerate() {
        if let Some(t) = table_of(o) {
            let id = matched[i].as_deref();
            let bt = id
                .and_then(|id| base_objs.get(id))
                .and_then(|b| table_of(b));
            let pt = id.and_then(|id| project.manifest.tables.get(id));
            src_fids.insert(
                o.name.clone(),
                reimport::field_ids(
                    &t,
                    bt.as_ref(),
                    pt,
                    decisions.field_id_hints.get(&o.name),
                ),
            );
        }
    }
    let mut base_fids = BTreeMap::new();
    for (id, o) in &base_objs {
        if let Some(t) = table_of(o) {
            base_fids.insert(
                o.name.clone(),
                reimport::field_ids(&t, None, project.manifest.tables.get(id), None),
            );
        }
    }

    let src_kinds: BTreeMap<&QualName, &ObjectBody> =
        src.iter().map(|o| (&o.name, &o.body)).collect();
    let base_kinds: BTreeMap<&QualName, &ObjectBody> =
        base_objs.values().map(|o| (&o.name, &o.body)).collect();
    let mut src_diags: Vec<Diagnostic> = Vec::new();
    let mut base_diags: Vec<Diagnostic> = Vec::new();
    let mut cxs = Cx {
        ids: &ids,
        kinds: src_kinds,
        fids: &src_fids,
        diagnostics: &mut src_diags,
    };
    let mut cxb = Cx {
        ids: &ids,
        kinds: base_kinds,
        fids: &base_fids,
        diagnostics: &mut base_diags,
    };

    // Merge every Object the Baseline or the Project knows.
    let id_src: BTreeMap<&str, usize> = matched
        .iter()
        .enumerate()
        .filter_map(|(i, m)| m.as_deref().map(|id| (id, i)))
        .collect();
    let mut order: Vec<String> = matched.iter().flatten().cloned().collect();
    order.extend(
        base_objs
            .keys()
            .filter(|id| !claimed.contains(*id))
            .cloned(),
    );
    let mut conflicts = Vec::new();
    let mut updates: Vec<(String, Vec<crate::merge::Edit>)> = Vec::new();
    let mut removals: Vec<String> = Vec::new();
    let mut readds: Vec<usize> = Vec::new();
    let mut relinks: Vec<String> = Vec::new();
    for id in &order {
        let b = base_objs.get(id.as_str()).copied();
        let si = id_src.get(id.as_str()).copied();
        let s = si.map(|i| &src[i]);
        if let (Some(b), Some(s)) = (b, s) {
            if b == s {
                continue; // the Source did not change it
            }
        }
        let proj = reimport::project_object(project, id, dialect);
        if proj.is_none() && in_project(id) {
            continue; // a kind import never creates: not ours
        }
        let bs = b.map(|b| state_of(&new_object(&mut cxb, id, b, None, None), dialect));
        let ss = s.map(|s| state_of(&new_object(&mut cxs, id, s, None, None), dialect));
        let ps = proj.as_ref().map(|p| state_of(p, dialect));
        let m = merge_object(
            id,
            bs.as_ref(),
            ps.as_ref(),
            ss.as_ref(),
            &decisions.resolutions,
        );
        let held = !m.conflicts.is_empty();
        for c in &m.conflicts {
            diagnostics.push(warn(
                merge_codes::CONFLICT,
                format!("{} (resolve `{}`)", c.message, c.key),
                Some(id.clone()),
            ));
        }
        conflicts.extend(m.conflicts);
        if held && rename_of.contains_key(id) {
            diagnostics.push(warn(
                merge_codes::HELD_BACK,
                format!("`{id}` is renamed in the Source but has conflicts; it is left as it is until they are resolved"),
                Some(id.clone()),
            ));
            continue;
        }
        if rename_of.contains_key(id) {
            relinks.push(id.clone());
        }
        match m.action {
            Action::Remove => removals.push(id.clone()),
            Action::Add => {
                if let Some(i) = si {
                    readds.push(i);
                }
            }
            Action::None => {
                if !m.edits.is_empty() {
                    updates.push((id.clone(), m.edits));
                }
            }
        }
        if held {
            continue; // Baseline entry stays, so the conflict returns
        }
        match s {
            Some(s) if m.action != Action::Remove => {
                next.objects.insert(id.clone(), s.clone());
            }
            _ if s.is_none() && !in_project(id) => {
                next.objects.shift_remove(id);
            }
            _ => {}
        }
    }

    // A removal is held back while something the merge keeps still needs it.
    let doomed: BTreeSet<String> = removals.iter().cloned().collect();
    let mut confirmed: Vec<String> = Vec::new();
    for id in removals {
        let blockers: Vec<String> =
            crate::command::impact(project, &crate::command::NoReservations, &id)
                .into_iter()
                .filter(|r| r.kind != crate::command::ReferenceKind::Layout)
                .filter(|r| !doomed.contains(&r.owner))
                .filter(|r| !dropped_by_updates(&updates, r, &id))
                .map(|r| r.from)
                .collect();
        if blockers.is_empty() {
            confirmed.push(id);
        } else {
            diagnostics.push(warn(
                merge_codes::REMOVAL_BLOCKED,
                format!(
                    "`{id}` is gone from the Source but is still used by {}; kept",
                    blockers.join(", ")
                ),
                Some(id.clone()),
            ));
        }
    }
    for id in &confirmed {
        next.objects.shift_remove(id);
    }

    // Groups: one per schema, for what is added or moved.
    let mut group_objs: Vec<&SourceObject> = adds.iter().map(|i| &src[*i]).collect();
    group_objs.extend(readds.iter().map(|i| &src[*i]));
    group_objs.extend(relinks.iter().map(|id| &src[rename_of[id]]));
    let mut changes: Vec<Change> = Vec::new();
    let mut group_of: BTreeMap<String, String> = BTreeMap::new();
    let mut schemas: Vec<&String> = Vec::new();
    for o in &group_objs {
        if let Some(s) = &o.name.schema {
            if !schemas.contains(&s) {
                schemas.push(s);
            }
        }
    }
    for schema in schemas {
        let want = slugify(schema);
        let reuse = next
            .groups
            .get(schema)
            .filter(|g| project.manifest.groups.contains_key(*g))
            .cloned()
            .or_else(|| {
                project
                    .manifest
                    .groups
                    .contains_key(&want)
                    .then(|| want.clone())
            });
        let gid = match reuse {
            Some(g) => g,
            None => {
                let id = if taken.contains(&want) {
                    unique(&taken, &format!("{want}_schema"))
                } else {
                    want
                };
                taken.insert(id.clone());
                changes.push(Change::AddGroup {
                    id: id.clone(),
                    parent: None,
                    display_name: Some(schema.clone()),
                });
                id
            }
        };
        next.groups.insert(schema.clone(), gid.clone());
        group_of.insert(schema.clone(), gid);
    }

    let source_ref = |o: &SourceObject| SourceRef {
        source: source.to_string(),
        dialect: cfg.dialect.clone(),
        schema: o.name.schema.clone(),
        db_name: o.name.name.clone(),
    };
    for &i in adds.iter().chain(readds.iter()) {
        let o = &src[i];
        let id = ids[&o.name].clone();
        let group = o.name.schema.as_ref().map(|s| group_of[s].clone());
        let no = new_object(&mut cxs, &id, o, group, Some(source_ref(o)));
        changes.push(Change::AddObject(Box::new(no)));
        next.objects.insert(id, o.clone());
    }
    for id in &relinks {
        let o = &src[rename_of[id]];
        let new_group = o.name.schema.as_ref().map(|s| group_of[s].clone());
        let old_group = base_objs[id.as_str()]
            .name
            .schema
            .as_ref()
            .and_then(|s| base.groups.get(s).cloned());
        let current = reimport::group_of_object(project, id).flatten();
        changes.push(Change::RelinkObject {
            id: id.clone(),
            source: source_ref(o),
            move_group: current == old_group && new_group != current,
            group: new_group,
        });
    }
    for (id, edits) in updates {
        changes.push(Change::UpdateObject { id, edits });
    }
    for id in confirmed {
        changes.push(Change::RemoveObject { id });
    }
    diagnostics.append(&mut src_diags);

    Plan {
        source: source.to_string(),
        dialect: cfg.dialect.clone(),
        changes,
        conflicts,
        renames,
        diagnostics,
        baseline: next,
        write_baseline: true,
    }
}

/// Whether the merge's own edits drop reference `r` to `removed` (a foreign
/// key the Source dropped, a view dependency it no longer lists).
fn dropped_by_updates(
    updates: &[(String, Vec<crate::merge::Edit>)],
    r: &crate::command::Reference,
    removed: &str,
) -> bool {
    use crate::command::ReferenceKind as K;
    use crate::merge::{Edit, Val};
    let Some((_, edits)) = updates.iter().find(|(id, _)| *id == r.owner) else {
        return false;
    };
    let owner_field = r.from.split_once('.').map_or("", |p| p.1);
    match r.kind {
        K::ForeignKey => {
            let key = format!("fk:{owner_field}");
            edits.iter().any(|e| match e {
                Edit::RemoveElement { element } => *element == key,
                Edit::Set {
                    element, attr, to, ..
                } => {
                    *element == key && attr == "references" && *to != Some(Val::Str(removed.into()))
                }
                _ => false,
            })
        }
        K::EnumField | K::SequenceDefault => {
            let (key, want) = if r.kind == K::EnumField {
                (format!("field:{owner_field}"), "enum")
            } else {
                (format!("field:{owner_field}"), "default.sequence")
            };
            edits.iter().any(|e| match e {
                Edit::Set {
                    element, attr, to, ..
                } => *element == key && attr == want && *to != Some(Val::Str(removed.into())),
                _ => false,
            })
        }
        K::ViewDependency => edits.iter().any(|e| match e {
            Edit::Set { attr, to, .. } if attr == "depends_on" => match to {
                Some(Val::List(l)) => !l.iter().any(|d| d == removed),
                _ => true,
            },
            _ => false,
        }),
        _ => false,
    }
}

struct Cx<'a> {
    ids: &'a BTreeMap<QualName, String>,
    /// Field Id of every column, by table.
    fids: &'a BTreeMap<QualName, indexmap::IndexMap<String, String>>,
    kinds: BTreeMap<&'a QualName, &'a ObjectBody>,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl Cx<'_> {
    fn body(&mut self, id: &str, o: &SourceObject) -> NewBody {
        match &o.body {
            ObjectBody::Table(t) => NewBody::Table(self.table(id, &o.name, t)),
            ObjectBody::View(v) => NewBody::View {
                definition: v.definition.clone(),
                depends_on: v
                    .depends_on
                    .iter()
                    .filter(|d| {
                        matches!(
                            self.kinds.get(d),
                            Some(ObjectBody::Table(_) | ObjectBody::View(_))
                        )
                    })
                    .filter_map(|d| self.ids.get(d))
                    .filter(|d| d.as_str() != id)
                    .cloned()
                    .collect(),
            },
            ObjectBody::Enum { values } => NewBody::Enum {
                values: values.clone(),
            },
            ObjectBody::Sequence {
                start,
                increment,
                min_value,
                max_value,
                cycle,
            } => NewBody::Sequence {
                start: *start,
                increment: *increment,
                min_value: *min_value,
                max_value: *max_value,
                cycle: *cycle,
            },
        }
    }

    fn id_of(&self, name: &QualName, want_enum: bool, want_seq: bool) -> Option<String> {
        let ok = match self.kinds.get(name)? {
            ObjectBody::Enum { .. } => want_enum,
            ObjectBody::Sequence { .. } => want_seq,
            _ => false,
        };
        ok.then(|| self.ids.get(name).cloned()).flatten()
    }

    fn table(&mut self, tid: &str, name: &QualName, t: &SourceTable) -> NewTable {
        let field_ids = self.fids.get(name).cloned().unwrap_or_default();
        let mut fields = Vec::new();
        for (name, c) in &t.columns {
            let fid = field_ids
                .get(name)
                .cloned()
                .unwrap_or_else(|| slugify(name));
            fields.push(self.field(&fid, name, c));
        }
        let map = |cols: &[String]| -> Option<Vec<String>> {
            cols.iter()
                .map(|c| field_ids.get(c.as_str()).cloned())
                .collect()
        };
        let mut out = NewTable {
            fields,
            ..NewTable::default()
        };
        out.primary_key = map(&t.primary_key).unwrap_or_default();
        let mut cids: BTreeSet<String> = BTreeSet::new();
        let mut cid = |name: &Option<String>, prefix: &str, cols: &[String]| {
            let base = match name {
                Some(n) => slugify(n),
                None => slugify(&format!("{prefix}_{}", cols.join("_"))),
            };
            let id = unique(&cids, &base);
            cids.insert(id.clone());
            id
        };
        for u in &t.unique {
            let Some(fields) = map(&u.columns) else {
                self.bad_column(tid, "unique constraint");
                continue;
            };
            out.unique.push(NewKey {
                id: cid(&u.name, "uq", &u.columns),
                db_name: u.name.clone(),
                fields,
            });
        }
        for i in &t.indexes {
            let Some(fields) = map(&i.columns) else {
                self.bad_column(tid, "index");
                continue;
            };
            out.indexes.push(NewIndex {
                id: cid(&i.name, "ix", &i.columns),
                db_name: i.name.clone(),
                fields,
                unique: i.unique,
            });
        }
        for (n, c) in t.checks.iter().enumerate() {
            let id = cid(&c.name, "ck", &[(n + 1).to_string()]);
            out.checks.push(NewCheck {
                id,
                db_name: c.name.clone(),
                expression: c.expression.clone(),
            });
        }
        for f in &t.foreign_keys {
            let Some(fields) = map(&f.columns) else {
                self.bad_column(tid, "foreign key");
                continue;
            };
            let target = self
                .ids
                .get(&f.references)
                .filter(|_| matches!(self.kinds.get(&f.references), Some(ObjectBody::Table(_))));
            let Some(target) = target else {
                self.diagnostics.push(warn(
                    codes::FK_DROPPED,
                    format!(
                        "foreign key {} of `{tid}` points at `{}`, which is not imported; dropped",
                        f.name.as_deref().unwrap_or("(unnamed)"),
                        f.references.display()
                    ),
                    Some(tid.to_string()),
                ));
                continue;
            };
            let references_fields = if f.references_columns.is_empty() {
                Vec::new()
            } else {
                let Some(ObjectBody::Table(_)) = self.kinds.get(&f.references) else {
                    continue;
                };
                let tmap = self.fids.get(&f.references).cloned().unwrap_or_default();
                let mapped: Option<Vec<String>> = f
                    .references_columns
                    .iter()
                    .map(|c| tmap.get(c.as_str()).cloned())
                    .collect();
                match mapped {
                    Some(m) => m,
                    None => {
                        self.bad_column(tid, "foreign key");
                        continue;
                    }
                }
            };
            out.foreign_keys.push(NewForeignKey {
                id: cid(&f.name, "fk", &f.columns),
                db_name: f.name.clone(),
                fields,
                references: target.clone(),
                references_fields,
                on_delete: f.on_delete.clone(),
                on_update: f.on_update.clone(),
            });
        }
        out
    }

    fn bad_column(&mut self, tid: &str, what: &str) {
        self.diagnostics.push(warn(
            codes::UNKNOWN_REFERENCE,
            format!("a {what} of `{tid}` names a column the table does not have; dropped"),
            Some(tid.to_string()),
        ));
    }

    fn field(&mut self, fid: &str, db_name: &str, c: &SourceColumn) -> NewField {
        let mut ty = c.ty.clone();
        let mut native = c.native.clone();
        let mut enum_ref = None;
        if ty == "enum" {
            match c
                .user_type
                .as_ref()
                .and_then(|u| self.id_of(u, true, false))
            {
                Some(e) => enum_ref = Some(e),
                None => {
                    // the enum is not imported: keep the type as text
                    ty = "string".into();
                    native = c.user_type.as_ref().map(|u| u.name.clone());
                }
            }
        }
        let identity = c.identity && ty == "integer";
        let default = if identity {
            None
        } else {
            c.default.as_ref().map(|d| self.default(&ty, d))
        };
        NewField {
            id: fid.to_string(),
            db_name: db_name.to_string(),
            bits: c
                .bits
                .filter(|_| matches!(ty.as_str(), "integer" | "float")),
            length: c
                .length
                .filter(|_| matches!(ty.as_str(), "string" | "binary")),
            precision: c.precision.filter(|_| ty == "decimal"),
            scale: c.scale.filter(|_| ty == "decimal"),
            timezone: c
                .timezone
                .filter(|_| matches!(ty.as_str(), "time" | "datetime")),
            native: native.filter(|_| enum_ref.is_none()),
            enum_ref,
            nullable: c.nullable && !identity,
            identity,
            default,
            comment: c.comment.clone(),
            ty,
        }
    }

    fn default(&self, ty: &str, d: &SourceDefault) -> NewDefault {
        let fits = |ok: &[&str]| ok.contains(&ty);
        let expr = |e: String| NewDefault::Expression { expression: e };
        match d {
            SourceDefault::Bool { value } if fits(&["boolean"]) => NewDefault::Value {
                value: Literal::Bool(*value),
            },
            SourceDefault::Bool { value } => expr(value.to_string()),
            SourceDefault::Int { value } if fits(&["integer", "float", "decimal"]) => {
                NewDefault::Value {
                    value: Literal::Int(*value),
                }
            }
            SourceDefault::Int { value } => expr(value.to_string()),
            SourceDefault::Float { value } if fits(&["float", "decimal"]) => NewDefault::Value {
                value: Literal::Float(*value),
            },
            SourceDefault::Float { value } => expr(value.to_string()),
            SourceDefault::Str { value }
                if fits(&[
                    "string", "binary", "date", "time", "datetime", "uuid", "json", "enum",
                    "decimal",
                ]) =>
            {
                NewDefault::Value {
                    value: Literal::Str(value.clone()),
                }
            }
            SourceDefault::Str { value } => expr(format!("'{}'", value.replace('\'', "''"))),
            SourceDefault::Expression { text } => expr(text.clone()),
            SourceDefault::Sequence { name } => match self.id_of(name, false, true) {
                Some(sequence) => NewDefault::Sequence { sequence },
                None => expr(format!("nextval('{}'::regclass)", name.display())),
            },
        }
    }
}
