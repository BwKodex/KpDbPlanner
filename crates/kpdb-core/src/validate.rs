//! Semantic validation of a parsed Manifest.
//!
//! Structural problems are errors. Dialect incompatibilities (only for the
//! Project's declared Dialects) and foreign key type mismatches are warnings
//! that never block. Unknown keys are warnings; `x-` keys are reserved and
//! never reported.

use std::collections::HashSet;

use crate::diagnostic::{code, Diagnostic, Severity};
use crate::model::{
    Extra, Field, Group, Literal, Manifest, ObjectKind, Table, DIALECTS, LOGICAL_TYPES,
    REFERENTIAL_ACTIONS, TRIGGER_EVENTS, TRIGGER_TIMINGS,
};
use crate::project::Locator;

/// Ids are slugs: lowercase letters, digits, `_` and `-`, starting with a
/// letter or digit. (No `.`: dots separate the segments of an Id path.)
pub fn is_valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// A Django app label: a Python-style identifier. It names the folder of the
/// generated `models.py`, so it can never hold a separator or `..`.
fn is_app_label(label: &str) -> bool {
    let mut cs = label.chars();
    cs.next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Turns a TOML key path into a located Diagnostic. The full-Project
/// [`Locator`] does it at open; the incremental path uses a per-chunk one.
pub(crate) trait Locate {
    fn diag(
        &self,
        severity: Severity,
        code: &'static str,
        message: String,
        toml_path: &[&str],
        id_path: Option<String>,
    ) -> Diagnostic;
}

impl Locate for Locator {
    fn diag(
        &self,
        severity: Severity,
        code: &'static str,
        message: String,
        toml_path: &[&str],
        id_path: Option<String>,
    ) -> Diagnostic {
        Locator::diag(self, severity, code, message, toml_path, id_path)
    }
}

struct Ctx<'a> {
    loc: &'a dyn Locate,
    /// The Project's declared Dialects (valid names only). Empty: no
    /// dialect-compatibility check runs.
    dialects: Vec<&'a str>,
    out: Vec<Diagnostic>,
}

impl Ctx<'_> {
    fn error(&mut self, code: &'static str, msg: String, toml: &[&str], id: &str) {
        let d = self.loc.diag(Severity::Error, code, msg, toml, id_path(id));
        self.out.push(d);
    }

    fn warn(&mut self, code: &'static str, msg: String, toml: &[&str], id: &str) {
        let d = self
            .loc
            .diag(Severity::Warning, code, msg, toml, id_path(id));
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
                id_path(id),
            );
            self.out.push(d);
        }
    }
}

/// The Id path for a Diagnostic; none for the Project root.
fn id_path(id: &str) -> Option<String> {
    (!id.is_empty()).then(|| id.to_string())
}

fn path_with<'a>(base: &[&'a str], key: &'a str) -> Vec<&'a str> {
    let mut p = base.to_vec();
    p.push(key);
    p
}

/// The Project's declared Dialects (valid names only).
fn valid_dialects(m: &Manifest) -> Vec<&str> {
    m.dialects
        .iter()
        .map(String::as_str)
        .filter(|d| DIALECTS.contains(d))
        .collect()
}

fn ctx<'a>(m: &'a Manifest, loc: &'a dyn Locate) -> Ctx<'a> {
    Ctx {
        loc,
        dialects: valid_dialects(m),
        out: Vec::new(),
    }
}

/// Whether `id` names an Object of any kind.
pub(crate) fn is_object(m: &Manifest, id: &str) -> bool {
    ObjectKind::ALL.into_iter().any(|k| has_kind(m, k, id))
}

pub(crate) fn has_kind(m: &Manifest, kind: ObjectKind, id: &str) -> bool {
    match kind {
        ObjectKind::Table => m.tables.contains_key(id),
        ObjectKind::View => m.views.contains_key(id),
        ObjectKind::Procedure => m.procedures.contains_key(id),
        ObjectKind::Trigger => m.triggers.contains_key(id),
        ObjectKind::Sequence => m.sequences.contains_key(id),
        ObjectKind::Enum => m.enums.contains_key(id),
    }
}

/// Root-level checks: unknown keys and the declared Dialects.
pub(crate) fn validate_root(m: &Manifest, loc: &dyn Locate) -> Vec<Diagnostic> {
    let mut cx = ctx(m, loc);
    cx.unknown_keys(&m.extra, &[], "");
    cx.unknown_keys(&m.targets.extra, &["targets"], "");
    if let Some(d) = &m.targets.django {
        cx.unknown_keys(&d.extra, &["targets", "django"], "");
    }
    if let Some(d) = &m.targets.django {
        let labels = d
            .default_app
            .iter()
            .map(|l| (l, vec!["targets", "django", "default_app"]))
            .chain(
                d.apps
                    .iter()
                    .map(|(g, l)| (l, vec!["targets", "django", "apps", g.as_str()])),
            );
        for (label, path) in labels {
            if !is_app_label(label) {
                cx.error(
                    code::INVALID_APP_LABEL,
                    format!(
                        "Django app label `{label}` must be a plain identifier (letters, digits, `_`; not starting with a digit)"
                    ),
                    &path,
                    "",
                );
            }
        }
    }
    for name in m.sources.keys() {
        if !crate::names::is_slug(name) {
            cx.error(
                code::INVALID_SOURCE_NAME,
                format!(
                    "source name `{name}` must use lowercase letters, digits, `_` and `-` (it names the Baseline file)"
                ),
                &["sources", name],
                "",
            );
        }
    }
    for d in &m.dialects {
        if !DIALECTS.contains(&d.as_str()) {
            cx.error(
                code::INVALID_DIALECT,
                format!("`{d}` is not a Dialect (one of {})", DIALECTS.join(", ")),
                &["dialects"],
                "",
            );
        }
    }
    cx.out
}

/// Checks of the Group tree; also returns every Group Id.
pub(crate) fn validate_groups(
    m: &Manifest,
    loc: &dyn Locate,
) -> (Vec<Diagnostic>, HashSet<String>) {
    let mut cx = ctx(m, loc);
    let mut ids = HashSet::new();
    let mut toml_path = vec!["groups"];
    walk_groups(&mut cx, &m.groups, &mut toml_path, &mut ids);
    (cx.out, ids.into_iter().map(String::from).collect())
}

/// Object Ids share one namespace across kinds; the later definition (in kind
/// order) is the one reported. `kind` is the definition being checked.
pub(crate) fn validate_id_unique(
    m: &Manifest,
    loc: &dyn Locate,
    kind: ObjectKind,
    id: &str,
) -> Vec<Diagnostic> {
    let mut cx = ctx(m, loc);
    let earlier = ObjectKind::ALL
        .into_iter()
        .take_while(|k| *k != kind)
        .find(|k| has_kind(m, *k, id));
    if let Some(earlier) = earlier {
        cx.error(
            code::DUPLICATE_OBJECT_ID,
            format!(
                "Id `{id}` is already used by a {}; Object Ids are unique across the whole Project",
                earlier.as_str()
            ),
            &[kind.section(), id],
            id,
        );
    }
    cx.out
}

/// `show <id>` and Layouts address Groups and Objects by one Id namespace, so
/// a Group and an Object may not share an Id.
pub(crate) fn validate_group_clash(
    m: &Manifest,
    loc: &dyn Locate,
    group_ids: &HashSet<String>,
    kind: ObjectKind,
    id: &str,
) -> Vec<Diagnostic> {
    let mut cx = ctx(m, loc);
    if group_ids.contains(id) {
        cx.error(
            code::GROUP_OBJECT_ID,
            format!(
                "Id `{id}` is used by both a group and a {}; Ids are unique across Groups and Objects",
                kind.as_str()
            ),
            &[kind.section(), id],
            id,
        );
    }
    cx.out
}

/// Everything about one Object that does not involve another Object's own
/// checks: its head, attributes, Fields and constraints. References to
/// other Objects are looked up in `m`.
pub(crate) fn validate_object(
    m: &Manifest,
    loc: &dyn Locate,
    group_ids: &HashSet<String>,
    kind: ObjectKind,
    id: &str,
) -> Vec<Diagnostic> {
    let mut cx = ctx(m, loc);
    match kind {
        ObjectKind::Table => {
            if let Some(table) = m.tables.get(id) {
                check_table(&mut cx, m, group_ids, id, table);
            }
        }
        ObjectKind::View => {
            if let Some(v) = m.views.get(id) {
                check_view(&mut cx, m, group_ids, id, v);
            }
        }
        ObjectKind::Procedure => {
            if let Some(p) = m.procedures.get(id) {
                check_object_head(&mut cx, kind, id, p.group.as_deref(), group_ids);
                cx.unknown_keys(&p.extra, &["procedures", id], id);
            }
        }
        ObjectKind::Trigger => {
            if let Some(t) = m.triggers.get(id) {
                check_trigger(&mut cx, m, group_ids, id, t);
            }
        }
        ObjectKind::Sequence => {
            if let Some(s) = m.sequences.get(id) {
                check_sequence(&mut cx, group_ids, id, s);
            }
        }
        ObjectKind::Enum => {
            if let Some(e) = m.enums.get(id) {
                check_enum(&mut cx, group_ids, id, e);
            }
        }
    }
    cx.out
}

/// Whose checks a Diagnostic came from. Incremental validation recomputes
/// the diagnostics of an owner whenever something it depends on changes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Owner {
    /// Reported while loading split storage, before validation.
    Loader,
    Root,
    Groups,
    IdUnique(ObjectKind, String),
    GroupClash(ObjectKind, String),
    Object(ObjectKind, String),
}

impl Owner {
    /// Where the owner's diagnostics sit in a full validation's output:
    /// (phase, kind rank, position in file order).
    pub fn order_key(&self, m: &Manifest) -> (u8, u8, usize) {
        let rank = |k: ObjectKind| ObjectKind::ALL.iter().position(|x| *x == k).unwrap_or(0) as u8;
        let pos = |k, id: &str| crate::index::position(m, k, id);
        match self {
            Owner::Loader => (0, 0, 0),
            Owner::Root => (1, 0, 0),
            Owner::Groups => (2, 0, 0),
            Owner::IdUnique(k, id) => (3, rank(*k), pos(*k, id)),
            Owner::GroupClash(k, id) => (4, rank(*k), pos(*k, id)),
            // Tables are validated after every other kind
            Owner::Object(k, id) => (5, (rank(*k) + 5) % 6, pos(*k, id)),
        }
    }

    /// Recompute this owner's diagnostics.
    pub fn validate(
        &self,
        m: &Manifest,
        loc: &dyn Locate,
        group_ids: &HashSet<String>,
    ) -> Vec<Diagnostic> {
        match self {
            Owner::Loader => Vec::new(),
            Owner::Root => validate_root(m, loc),
            Owner::Groups => validate_groups(m, loc).0,
            Owner::IdUnique(k, id) => validate_id_unique(m, loc, *k, id),
            Owner::GroupClash(k, id) => validate_group_clash(m, loc, group_ids, *k, id),
            Owner::Object(k, id) => validate_object(m, loc, group_ids, *k, id),
        }
    }
}

/// Validate a whole Project, in a stable order: root, Groups, Id checks,
/// then the Objects kind by kind (Tables last). Each Diagnostic comes with
/// the owner that produced it.
pub(crate) fn validate_tagged(m: &Manifest, loc: &Locator) -> Vec<(Owner, Diagnostic)> {
    let mut out: Vec<(Owner, Diagnostic)> = Vec::new();
    let mut push = |owner: Owner, ds: Vec<Diagnostic>| {
        out.extend(ds.into_iter().map(|d| (owner.clone(), d)));
    };
    push(Owner::Root, validate_root(m, loc));
    let (g, group_ids) = validate_groups(m, loc);
    push(Owner::Groups, g);
    for (id, kind) in m.objects() {
        push(
            Owner::IdUnique(kind, id.to_string()),
            validate_id_unique(m, loc, kind, id),
        );
    }
    for (id, kind) in m.objects() {
        push(
            Owner::GroupClash(kind, id.to_string()),
            validate_group_clash(m, loc, &group_ids, kind, id),
        );
    }
    for kind in ObjectKind::ALL {
        if kind == ObjectKind::Table {
            continue;
        }
        for id in m.ids(kind) {
            push(
                Owner::Object(kind, id.to_string()),
                validate_object(m, loc, &group_ids, kind, id),
            );
        }
    }
    for id in m.ids(ObjectKind::Table) {
        push(
            Owner::Object(ObjectKind::Table, id.to_string()),
            validate_object(m, loc, &group_ids, ObjectKind::Table, id),
        );
    }
    out
}

fn check_table(cx: &mut Ctx, m: &Manifest, group_ids: &HashSet<String>, tid: &str, table: &Table) {
    check_object_head(
        cx,
        ObjectKind::Table,
        tid,
        table.group.as_deref(),
        group_ids,
    );
    check_field_list(
        cx,
        table,
        &table.primary_key,
        "primary key",
        &["tables", tid, "primary_key"],
        tid,
    );
    cx.unknown_keys(&table.extra, &["tables", tid], tid);
    for (fid, field) in &table.fields {
        check_field(cx, m, tid, table, fid, field);
    }
    check_constraints(cx, m, tid, table);
}

fn check_view(
    cx: &mut Ctx,
    m: &Manifest,
    group_ids: &HashSet<String>,
    id: &str,
    v: &crate::model::View,
) {
    check_object_head(cx, ObjectKind::View, id, v.group.as_deref(), group_ids);
    for dep in &v.depends_on {
        if dep == id || !is_object(m, dep) {
            let why = if dep == id {
                "a view cannot depend on itself"
            } else {
                "it is not an Object"
            };
            cx.error(
                code::UNKNOWN_VIEW_DEPENDENCY,
                format!("view `{id}` depends on `{dep}`: {why}"),
                &["views", id, "depends_on"],
                id,
            );
        }
    }
    cx.unknown_keys(&v.extra, &["views", id], id);
}

fn check_trigger(
    cx: &mut Ctx,
    m: &Manifest,
    group_ids: &HashSet<String>,
    id: &str,
    t: &crate::model::Trigger,
) {
    check_object_head(cx, ObjectKind::Trigger, id, t.group.as_deref(), group_ids);
    if !m.tables.contains_key(&t.table) {
        cx.error(
            code::UNKNOWN_TRIGGER_TABLE,
            format!(
                "trigger `{id}` is on table `{}`, which does not exist",
                t.table
            ),
            &["triggers", id, "table"],
            id,
        );
    }
    if let Some(timing) = t
        .timing
        .as_ref()
        .filter(|x| !TRIGGER_TIMINGS.contains(&x.as_str()))
    {
        cx.error(
            code::INVALID_ATTRIBUTE,
            format!(
                "`{timing}` is not a trigger timing (one of {})",
                TRIGGER_TIMINGS.join(", ")
            ),
            &["triggers", id, "timing"],
            id,
        );
    }
    let mut seen = HashSet::new();
    for e in &t.events {
        let msg = if !TRIGGER_EVENTS.contains(&e.as_str()) {
            Some(format!(
                "`{e}` is not a trigger event (one of {})",
                TRIGGER_EVENTS.join(", ")
            ))
        } else if !seen.insert(e) {
            Some(format!("trigger event `{e}` is listed more than once"))
        } else {
            None
        };
        if let Some(msg) = msg {
            cx.error(
                code::INVALID_ATTRIBUTE,
                msg,
                &["triggers", id, "events"],
                id,
            );
        }
    }
    cx.unknown_keys(&t.extra, &["triggers", id], id);
}

fn check_sequence(cx: &mut Ctx, group_ids: &HashSet<String>, id: &str, s: &crate::model::Sequence) {
    check_object_head(cx, ObjectKind::Sequence, id, s.group.as_deref(), group_ids);
    if s.increment == Some(0) {
        cx.error(
            code::INVALID_ATTRIBUTE,
            "`increment` cannot be 0".into(),
            &["sequences", id, "increment"],
            id,
        );
    }
    if let (Some(lo), Some(hi)) = (s.min_value, s.max_value) {
        if lo > hi {
            cx.error(
                code::INVALID_ATTRIBUTE,
                format!("`min_value` ({lo}) cannot exceed `max_value` ({hi})"),
                &["sequences", id, "min_value"],
                id,
            );
        }
    }
    cx.unknown_keys(&s.extra, &["sequences", id], id);
}

fn check_enum(cx: &mut Ctx, group_ids: &HashSet<String>, id: &str, e: &crate::model::Enum) {
    check_object_head(cx, ObjectKind::Enum, id, e.group.as_deref(), group_ids);
    cx.unknown_keys(&e.extra, &["enums", id], id);
    if e.values.is_empty() {
        cx.error(
            code::INVALID_ATTRIBUTE,
            format!("enum `{id}` has no values"),
            &["enums", id],
            id,
        );
    }
    let mut stored = HashSet::new();
    for (vid, v) in &e.values {
        let path = format!("{id}.{vid}");
        cx.check_id(vid, &["enums", id, "values", vid]);
        let db_value = v.value.as_deref().unwrap_or(vid);
        if !stored.insert(db_value) {
            cx.error(
                code::INVALID_ATTRIBUTE,
                format!("enum `{id}` stores `{db_value}` for more than one value"),
                &["enums", id, "values", vid],
                &path,
            );
        }
        cx.unknown_keys(&v.extra, &["enums", id, "values", vid], &path);
    }
}

/// What every Object kind shares: a valid Id and an existing Group.
fn check_object_head(
    cx: &mut Ctx,
    kind: ObjectKind,
    id: &str,
    group: Option<&str>,
    group_ids: &HashSet<String>,
) {
    cx.check_id(id, &[kind.section(), id]);
    if let Some(g) = group.filter(|g| !group_ids.contains(*g)) {
        cx.error(
            code::UNKNOWN_GROUP,
            format!(
                "{} `{id}` is in group `{g}`, which does not exist",
                kind.as_str()
            ),
            &[kind.section(), id, "group"],
            id,
        );
    }
}

/// Each Field Id in `list` must exist on `table` and appear once.
fn check_field_list(
    cx: &mut Ctx,
    table: &Table,
    list: &[String],
    what: &str,
    toml: &[&str],
    id: &str,
) {
    let mut seen = HashSet::new();
    for f in list {
        if !table.fields.contains_key(f) {
            cx.error(
                code::UNKNOWN_KEY_FIELD,
                format!(
                    "{what} names field `{f}`, which `{}` does not have",
                    toml[1]
                ),
                toml,
                id,
            );
        } else if !seen.insert(f) {
            cx.error(
                code::DUPLICATE_KEY_FIELD,
                format!("{what} names field `{f}` more than once"),
                toml,
                id,
            );
        }
    }
}

/// Like [`check_field_list`] for a list that must also be non-empty.
fn check_key_fields(
    cx: &mut Ctx,
    table: &Table,
    list: &[String],
    what: &str,
    toml: &[&str],
    id: &str,
) {
    if list.is_empty() {
        cx.error(
            code::EMPTY_FIELD_LIST,
            format!("{what} names no fields"),
            toml,
            id,
        );
    }
    check_field_list(cx, table, list, what, toml, id);
}

fn check_field(cx: &mut Ctx, m: &Manifest, tid: &str, table: &Table, fid: &str, f: &Field) {
    let path = format!("{tid}.{fid}");
    let base = ["tables", tid, "fields", fid];
    cx.check_id(fid, &base);
    let known = LOGICAL_TYPES.contains(&f.ty.as_str());
    if !known {
        cx.error(
            code::UNKNOWN_TYPE,
            format!("unknown logical type `{}`", f.ty),
            &path_with(&base, "type"),
            &path,
        );
    } else {
        let ty = f.ty.as_str();
        let rules: [(&str, bool, &[&str]); 7] = [
            ("enum", f.enum_ref.is_some(), &["enum"]),
            ("bits", f.bits.is_some(), &["integer", "float"]),
            ("unsigned", f.unsigned.is_some(), &["integer"]),
            ("length", f.length.is_some(), &["string", "binary"]),
            ("precision", f.precision.is_some(), &["decimal"]),
            ("scale", f.scale.is_some(), &["decimal"]),
            ("timezone", f.timezone.is_some(), &["time", "datetime"]),
        ];
        for (key, present, types) in rules {
            if present && !types.contains(&ty) {
                cx.error(
                    code::INAPPLICABLE_ATTRIBUTE,
                    format!(
                        "`{key}` does not apply to type `{ty}` (it applies to {})",
                        types.join(", ")
                    ),
                    &path_with(&base, key),
                    &path,
                );
            }
        }
    }
    if let Some(e) = f.enum_ref.as_ref().filter(|e| !m.enums.contains_key(*e)) {
        cx.error(
            code::UNKNOWN_ENUM,
            format!("field `{fid}` uses enum `{e}`, which does not exist"),
            &path_with(&base, "enum"),
            &path,
        );
    }
    if let Some(b) = f.bits {
        let allowed: &[u32] = if f.ty == "float" {
            &[32, 64]
        } else {
            &[8, 16, 32, 64]
        };
        if !allowed.contains(&b) {
            cx.error(
                code::INVALID_ATTRIBUTE,
                format!(
                    "`bits` must be one of {} for `{}`, not {b}",
                    allowed
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(", "),
                    f.ty
                ),
                &path_with(&base, "bits"),
                &path,
            );
        }
    }
    for (key, v) in [("length", f.length), ("precision", f.precision)] {
        if v == Some(0) {
            cx.error(
                code::INVALID_ATTRIBUTE,
                format!("`{key}` must be at least 1"),
                &path_with(&base, key),
                &path,
            );
        }
    }
    if let (Some(p), Some(s)) = (f.precision, f.scale) {
        if s > p {
            cx.error(
                code::INVALID_ATTRIBUTE,
                format!("`scale` ({s}) cannot exceed `precision` ({p})"),
                &path_with(&base, "scale"),
                &path,
            );
        }
    }

    for (d, native) in &f.native {
        let p = [base[0], base[1], base[2], base[3], "native", d.as_str()];
        if !DIALECTS.contains(&d.as_str()) {
            cx.error(
                code::INVALID_DIALECT,
                format!("`{d}` is not a Dialect (one of {})", DIALECTS.join(", ")),
                &p,
                &path,
            );
        } else if native.trim().is_empty() {
            cx.error(
                code::INVALID_ATTRIBUTE,
                format!("native type for `{d}` is empty"),
                &p,
                &path,
            );
        }
    }

    if f.identity {
        let ip = path_with(&base, "identity");
        if known && f.ty != "integer" {
            cx.error(
                code::INVALID_IDENTITY,
                format!("identity requires an integer Field, not `{}`", f.ty),
                &ip,
                &path,
            );
        }
        if f.nullable {
            cx.error(
                code::INVALID_IDENTITY,
                "an identity Field cannot be nullable".into(),
                &ip,
                &path,
            );
        }
        if f.default.is_some() {
            cx.error(
                code::INVALID_IDENTITY,
                "an identity Field cannot also have a default".into(),
                &path_with(&base, "default"),
                &path,
            );
        }
    }

    if let Some(d) = &f.default {
        let dp = path_with(&base, "default");
        let set = [
            d.value.is_some(),
            d.expression.is_some(),
            d.sequence.is_some(),
        ]
        .iter()
        .filter(|b| **b)
        .count();
        if set != 1 {
            cx.error(
                code::INVALID_DEFAULT,
                "a default needs exactly one of `value`, `expression` or `sequence`".into(),
                &dp,
                &path,
            );
        }
        if d.expression.as_ref().is_some_and(|e| e.trim().is_empty()) {
            cx.error(
                code::INVALID_DEFAULT,
                "default expression is empty".into(),
                &dp,
                &path,
            );
        }
        if let Some(s) = d.sequence.as_ref() {
            if !is_valid_id(s) {
                cx.error(
                    code::INVALID_DEFAULT,
                    format!("default sequence `{s}` is not a valid Id"),
                    &dp,
                    &path,
                );
            } else if !m.sequences.contains_key(s) {
                cx.error(
                    code::UNKNOWN_SEQUENCE,
                    format!("default sequence `{s}` does not exist"),
                    &dp,
                    &path,
                );
            }
        }
        if let Some(v) = &d.value {
            if known && !literal_fits(&f.ty, v) {
                cx.error(
                    code::INVALID_DEFAULT,
                    format!("default value does not fit type `{}`", f.ty),
                    &dp,
                    &path,
                );
            }
        }
        cx.unknown_keys(&d.extra, &dp, &path);
    }
    cx.unknown_keys(&f.extra, &base, &path);

    // Dialect compatibility (warnings). A native type for the Dialect wins
    // over the Logical type, so type-driven checks skip that Dialect.
    for d in cx.dialects.clone() {
        let typed = !f.native.contains_key(d);
        if typed && f.unsigned == Some(true) && ["mssql", "postgresql", "sqlite"].contains(&d) {
            cx.warn(
                code::DIALECT_UNSIGNED,
                format!("{d} has no unsigned integers"),
                &path_with(&base, "unsigned"),
                &path,
            );
        }
        if typed && f.timezone == Some(true) && ["mysql", "mariadb", "sqlite"].contains(&d) {
            cx.warn(
                code::DIALECT_TIMEZONE,
                format!("{d} has no time-zone-aware time types"),
                &path_with(&base, "timezone"),
                &path,
            );
        }
        if typed && f.ty == "enum" && ["mssql", "sqlite"].contains(&d) {
            cx.warn(
                code::DIALECT_ENUM,
                format!("{d} has no enum type"),
                &path_with(&base, "type"),
                &path,
            );
        }
        if typed && f.ty == "integer" && f.bits == Some(8) && d == "postgresql" {
            cx.warn(
                code::DIALECT_SMALL_INT,
                "postgresql has no 8-bit integer type".into(),
                &path_with(&base, "bits"),
                &path,
            );
        }
        if f.default.as_ref().is_some_and(|x| x.sequence.is_some())
            && ["mysql", "sqlite"].contains(&d)
        {
            cx.warn(
                code::DIALECT_SEQUENCE,
                format!("{d} has no sequences"),
                &path_with(&base, "default"),
                &path,
            );
        }
        if f.identity && d == "sqlite" && table.primary_key != [fid] {
            cx.warn(
                code::DIALECT_IDENTITY,
                "sqlite autoincrement needs the Field to be the whole primary key".into(),
                &path_with(&base, "identity"),
                &path,
            );
        }
    }
}

fn literal_fits(ty: &str, v: &Literal) -> bool {
    matches!(
        (ty, v),
        ("boolean", Literal::Bool(_))
            | ("integer", Literal::Int(_))
            | ("float", Literal::Float(_) | Literal::Int(_))
            | (
                "decimal",
                Literal::Float(_) | Literal::Int(_) | Literal::Str(_)
            )
            | (
                "string" | "binary" | "date" | "time" | "datetime" | "uuid" | "json" | "enum",
                Literal::Str(_)
            )
    )
}

fn check_constraints(cx: &mut Ctx, m: &Manifest, tid: &str, table: &Table) {
    // Constraint Ids share one namespace per Table, across all kinds.
    let mut ids: HashSet<String> = HashSet::new();
    let mut claim = |cx: &mut Ctx, kid: &str, toml: &[&str]| {
        cx.check_id(kid, toml);
        if !ids.insert(kid.to_string()) {
            cx.error(
                code::DUPLICATE_CONSTRAINT_ID,
                format!("constraint Id `{kid}` is used more than once in `{tid}`"),
                toml,
                &format!("{tid}.{kid}"),
            );
        }
    };

    for (kid, u) in &table.unique {
        let base = ["tables", tid, "unique", kid.as_str()];
        let path = format!("{tid}.{kid}");
        claim(cx, kid, &base);
        check_key_fields(cx, table, &u.fields, "unique constraint", &base, &path);
        cx.unknown_keys(&u.extra, &base, &path);
    }
    for (kid, ix) in &table.indexes {
        let base = ["tables", tid, "indexes", kid.as_str()];
        let path = format!("{tid}.{kid}");
        claim(cx, kid, &base);
        check_key_fields(cx, table, &ix.fields, "index", &base, &path);
        cx.unknown_keys(&ix.extra, &base, &path);
    }
    for (kid, c) in &table.checks {
        let base = ["tables", tid, "checks", kid.as_str()];
        let path = format!("{tid}.{kid}");
        claim(cx, kid, &base);
        if c.expression.trim().is_empty() {
            cx.error(
                code::EMPTY_CHECK,
                format!("check constraint `{kid}` has an empty expression"),
                &base,
                &path,
            );
        }
        cx.unknown_keys(&c.extra, &base, &path);
    }
    for (kid, fk) in &table.foreign_keys {
        let path = format!("{tid}.{kid}");
        let base = ["tables", tid, "foreign_keys", kid.as_str()];
        claim(cx, kid, &base);
        let fields_at = path_with(&base, "fields");
        let what = format!("foreign key `{kid}`");
        check_key_fields(cx, table, &fk.fields, &what, &fields_at, &path);
        check_actions(cx, fk, &base, &path);
        match m.tables.get(&fk.references) {
            None => cx.error(
                code::UNKNOWN_FK_TARGET,
                format!(
                    "foreign key `{kid}` references table `{}`, which does not exist",
                    fk.references
                ),
                &path_with(&base, "references"),
                &path,
            ),
            Some(target) => {
                for f in &fk.references_fields {
                    if !target.fields.contains_key(f) {
                        cx.error(
                            code::UNKNOWN_KEY_FIELD,
                            format!(
                                "foreign key `{kid}` references field `{f}`, which `{}` does not have",
                                fk.references
                            ),
                            &path_with(&base, "references_fields"),
                            &path,
                        );
                    }
                }
                check_fk_columns(cx, table, fk, target, kid, &base, &path);
            }
        }
        cx.unknown_keys(&fk.extra, &base, &path);
    }
}

fn check_actions(cx: &mut Ctx, fk: &crate::model::ForeignKey, base: &[&str], path: &str) {
    for (key, action) in [("on_delete", &fk.on_delete), ("on_update", &fk.on_update)] {
        let Some(a) = action else { continue };
        if !REFERENTIAL_ACTIONS.contains(&a.as_str()) {
            cx.error(
                code::INVALID_ACTION,
                format!(
                    "`{a}` is not a referential action (one of {})",
                    REFERENTIAL_ACTIONS.join(", ")
                ),
                &path_with(base, key),
                path,
            );
        } else if a == "set_default" {
            for d in cx.dialects.clone() {
                if ["mysql", "mariadb"].contains(&d) {
                    cx.warn(
                        code::DIALECT_SET_DEFAULT,
                        format!("{d} does not support `set_default` referential actions"),
                        &path_with(base, key),
                        path,
                    );
                }
            }
        }
    }
}

/// Column count must match the referenced key (explicit `references_fields`,
/// else the target's primary key); differing types are a warning.
fn check_fk_columns(
    cx: &mut Ctx,
    table: &Table,
    fk: &crate::model::ForeignKey,
    target: &Table,
    kid: &str,
    base: &[&str],
    path: &str,
) {
    let refs: &[String] = if fk.references_fields.is_empty() {
        &target.primary_key
    } else {
        &fk.references_fields
    };
    let fields_at = path_with(base, "fields");
    if refs.len() != fk.fields.len() {
        cx.error(
            code::FK_ARITY,
            format!(
                "foreign key `{kid}` has {} field(s) but the referenced key has {}",
                fk.fields.len(),
                refs.len()
            ),
            &fields_at,
            path,
        );
        return;
    }
    for (a, b) in fk.fields.iter().zip(refs) {
        if let (Some(fa), Some(fb)) = (table.fields.get(a), target.fields.get(b)) {
            if let Some(why) = type_mismatch(fa, fb) {
                cx.warn(
                    code::FK_TYPE_MISMATCH,
                    format!(
                        "foreign key `{kid}`: `{a}` differs from `{}.{b}` ({why})",
                        fk.references
                    ),
                    &fields_at,
                    path,
                );
            }
        }
    }
}

/// How two Fields' types differ, if they do. Length differences are not
/// reported (string widths routinely differ); unspecified options are not
/// compared.
fn type_mismatch(a: &Field, b: &Field) -> Option<String> {
    if a.ty != b.ty {
        return Some(format!("{} vs {}", a.ty, b.ty));
    }
    if a.ty == "integer" {
        if let (Some(x), Some(y)) = (a.bits, b.bits) {
            if x != y {
                return Some(format!("{x}-bit vs {y}-bit"));
            }
        }
        if a.unsigned.unwrap_or(false) != b.unsigned.unwrap_or(false) {
            return Some("signed vs unsigned".into());
        }
    }
    if a.ty == "decimal"
        && a.precision.is_some()
        && b.precision.is_some()
        && (a.precision, a.scale) != (b.precision, b.scale)
    {
        return Some("precision or scale".into());
    }
    None
}

fn walk_groups<'a>(
    cx: &mut Ctx,
    groups: &'a indexmap::IndexMap<String, Group>,
    toml_path: &mut Vec<&'a str>,
    seen: &mut HashSet<&'a str>,
) {
    for (gid, g) in groups {
        let is_cycle = toml_path.iter().skip(1).step_by(2).any(|a| a == gid);
        toml_path.push(gid);
        cx.check_id(gid, toml_path);
        if is_cycle {
            cx.error(
                code::GROUP_CYCLE,
                format!("group `{gid}` is nested inside itself; Groups form a strict tree"),
                toml_path,
                gid,
            );
        } else if !seen.insert(gid) {
            cx.error(
                code::DUPLICATE_GROUP_ID,
                format!("group Id `{gid}` is used more than once"),
                toml_path,
                gid,
            );
        }
        cx.unknown_keys(&g.extra, toml_path, gid);
        crate::color::check_group(
            g.color.as_deref(),
            gid,
            toml_path,
            &mut |sev, c, m, p, i| {
                if sev == Severity::Error {
                    cx.error(c, m, p, i)
                } else {
                    cx.warn(c, m, p, i)
                }
            },
        );
        toml_path.push("groups");
        walk_groups(cx, &g.groups, toml_path, seen);
        toml_path.pop();
        toml_path.pop();
    }
}
