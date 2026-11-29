//! Turning the Project's changes into edits of the code.
//!
//! The Project's side of the story is the generated model (see
//! [`super::lens`]): to carry a change over, the schema-bearing parts of the
//! user's own statement are made to say what the generated one says, and
//! nothing else is touched. For a field that means the Field class, and the
//! arguments that describe the column (`max_length`, `null`, `db_column`,
//! ...); arguments sync does not know (`help_text`, `validators`) stay.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use kpdb_core::merge::Edit;
use kpdb_core::{Diagnostic, Severity};

use super::lens::Lens;
use super::pyedit::{self, Call, Class, TextEdit};
use super::{codes, diag, CodeChange};
use crate::PyFile;

/// The arguments that describe a column's type.
const TYPE_KWARGS: &[&str] = &["max_length", "max_digits", "decimal_places", "choices"];

/// What a changed attribute of a Field means for the statement: the
/// arguments it governs, and whether the Field class too.
fn governs(attr: &str) -> Option<(&'static [&'static str], bool)> {
    Some(match attr {
        "type" | "bits" | "length" | "precision" | "scale" | "identity" | "enum" | "timezone" => {
            (TYPE_KWARGS, true)
        }
        "nullable" => (&["null"], false),
        "db_name" => (&["db_column"], false),
        "comment" => (&["db_comment"], false),
        a if a.starts_with("default.") => (&["default", "db_default"], false),
        _ => return None,
    })
}

#[derive(Default)]
struct FieldPatch {
    keys: BTreeSet<&'static str>,
    class: bool,
    /// The foreign key changed: class, target and relation arguments too.
    relation: bool,
}

const RELATION_KWARGS: &[&str] = &["on_delete", "to_field", "related_name", "db_column"];

/// What the Project pins for a Field in the code (the `x-django` slot).
#[derive(Default, Clone)]
pub(crate) struct Pinned {
    pub class: bool,
    pub kwargs: BTreeSet<String>,
}

pub(crate) struct Patcher<'a> {
    files: &'a [PyFile],
    code_idx: Vec<Vec<Class>>,
    gen: &'a [PyFile],
    gen_idx: Vec<Vec<Class>>,
    code: &'a Lens,
    project: &'a Lens,
    pub edits: Vec<Vec<TextEdit>>,
    pub changes: Vec<CodeChange>,
    pub diagnostics: Vec<Diagnostic>,
    fields: BTreeMap<(String, usize, usize, String), FieldPatch>,
    /// Files that do not exist yet: path and text.
    pub new_files: BTreeMap<String, String>,
    pinned: &'a dyn Fn(&str, &str) -> Pinned,
}

impl<'a> Patcher<'a> {
    pub fn new(
        files: &'a [PyFile],
        gen: &'a [PyFile],
        code: &'a Lens,
        project: &'a Lens,
        pinned: &'a dyn Fn(&str, &str) -> Pinned,
    ) -> Self {
        Patcher {
            files,
            code_idx: files.iter().map(|f| pyedit::index(&f.text)).collect(),
            gen,
            gen_idx: gen.iter().map(|f| pyedit::index(&f.text)).collect(),
            code,
            project,
            edits: vec![Vec::new(); files.len()],
            changes: Vec::new(),
            diagnostics: Vec::new(),
            fields: BTreeMap::new(),
            new_files: BTreeMap::new(),
            pinned,
        }
    }

    fn code_class(&self, id: &str) -> Option<(usize, usize)> {
        let info = self.code.objects.get(id)?.class.as_ref()?;
        let fi = self.files.iter().position(|f| f.path == info.file)?;
        let ci = self.code_idx[fi]
            .iter()
            .position(|c| c.name == info.class)?;
        Some((fi, ci))
    }

    fn gen_class(&self, id: &str) -> Option<(usize, usize)> {
        self.gen_idx.iter().enumerate().find_map(|(fi, cs)| {
            cs.iter()
                .position(|c| c.marker.as_deref() == Some(id))
                .map(|ci| (fi, ci))
        })
    }

    fn not_patched(&mut self, id: &str, what: String) {
        self.diagnostics.push(diag(
            Severity::Warning,
            codes::NOT_PATCHED,
            format!("{what}; not patched into the code"),
            Some(id),
        ));
    }

    fn note(&mut self, id: &str, file: usize, e: &Edit) {
        self.changes.push(CodeChange {
            id: id.to_string(),
            file: self.files[file].path.clone(),
            description: e.describe(),
        });
    }

    /// Mark the model of Object `id` (new in the code, just imported) and its
    /// fields with `kpdb:` markers, so renames survive.
    pub fn mark_imported(&mut self, id: &str) {
        let Some((fi, ci)) = self.code_class(id) else {
            return;
        };
        let Some(obj) = self.code.objects.get(id) else {
            return;
        };
        let class = &self.code_idx[fi][ci];
        let text = &self.files[fi].text;
        let mut edits = Vec::new();
        if class.marker.is_none() {
            edits.push(TextEdit {
                range: class.header_end..class.header_end,
                text: format!("  # kpdb:{id}"),
            });
        }
        let kpdb_core::plan::NewBody::Table(t) = &obj.new.body else {
            return;
        };
        let columns = obj
            .class
            .as_ref()
            .map(|c| c.columns.clone())
            .unwrap_or_default();
        for f in &class.fields {
            if f.marker.is_some() {
                continue;
            }
            let Some(col) = columns.iter().find(|(a, _)| *a == f.attr).map(|(_, c)| c) else {
                continue;
            };
            let Some(field) = t.fields.iter().find(|x| &x.db_name == col) else {
                continue;
            };
            let at = pyedit::line_end(text, f.lines.end.saturating_sub(1).max(f.lines.start));
            edits.push(TextEdit {
                range: at..at,
                text: format!("  # kpdb:{id}.{}", field.id),
            });
        }
        self.changes.push(CodeChange {
            id: id.to_string(),
            file: self.files[fi].path.clone(),
            description: format!(
                "mark model `{}` and its fields with `# kpdb:{id}` markers",
                class.name
            ),
        });
        self.edits[fi].extend(edits);
    }

    /// Mark a field new in the code (just imported into an existing model).
    pub fn mark_field(&mut self, id: &str, fid: &str) {
        let Some((fi, ci, k)) = self.field_of(id, fid) else {
            return;
        };
        let f = &self.code_idx[fi][ci].fields[k];
        if f.marker.is_some() {
            return;
        }
        let at = pyedit::line_end(
            &self.files[fi].text,
            f.lines.end.saturating_sub(1).max(f.lines.start),
        );
        self.edits[fi].push(TextEdit {
            range: at..at,
            text: format!("  # kpdb:{id}.{fid}"),
        });
        self.changes.push(CodeChange {
            id: id.to_string(),
            file: self.files[fi].path.clone(),
            description: format!("mark field `{}` with `# kpdb:{id}.{fid}`", f.attr),
        });
    }

    /// Generate the model of Object `id` (new in the Project) into the code.
    pub fn add_object(&mut self, id: &str) {
        let Some((gfi, gci)) = self.gen_class(id) else {
            self.not_patched(
                id,
                format!("`{id}` has no model to generate (views, procedures and the like)"),
            );
            return;
        };
        let path = self.gen[gfi].path.clone();
        let block = self.gen[gfi].text[self.gen_idx[gfi][gci].lines.clone()]
            .trim_end()
            .to_string();
        let class = self.gen_idx[gfi][gci].name.clone();
        if let Some(fi) = self.files.iter().position(|f| f.path == path) {
            let text = &self.files[fi].text;
            let at = text.len();
            let lead = if text.is_empty() || text.ends_with('\n') {
                "\n\n"
            } else {
                "\n\n\n"
            };
            self.edits[fi].push(TextEdit {
                range: at..at,
                text: format!("{lead}{block}\n"),
            });
        } else {
            let entry = self
                .new_files
                .entry(path.clone())
                .or_insert_with(|| "from django.db import models\n".to_string());
            entry.push_str(&format!("\n\n{block}\n"));
        }
        self.changes.push(CodeChange {
            id: id.to_string(),
            file: path,
            description: format!("add model `{class}`"),
        });
    }

    /// Delete the model of Object `id` (gone from the Project).
    pub fn remove_object(&mut self, id: &str) {
        let Some((fi, ci)) = self.code_class(id) else {
            return;
        };
        let text = &self.files[fi].text;
        let class = &self.code_idx[fi][ci];
        let mut range = class.lines.clone();
        // take the blank lines that separated it, from after it, or from
        // before it when nothing follows
        let blank = |from: usize| {
            let mut end = from;
            while text[end..].starts_with('\n') || text[end..].starts_with("\r\n") {
                end = pyedit::line_end_incl(text, end);
            }
            end
        };
        range.end = blank(range.end);
        if range.end == text.len() {
            while range.start > 0 {
                let prev = pyedit::line_start(text, range.start - 1);
                if text[prev..range.start].trim().is_empty() {
                    range.start = prev;
                } else {
                    break;
                }
            }
        }
        self.changes.push(CodeChange {
            id: id.to_string(),
            file: self.files[fi].path.clone(),
            description: format!("remove model `{}`", class.name),
        });
        self.edits[fi].push(TextEdit {
            range,
            text: String::new(),
        });
    }

    fn field_of(&self, id: &str, fid: &str) -> Option<(usize, usize, usize)> {
        let (fi, ci) = self.code_class(id)?;
        let obj = self.code.objects.get(id)?;
        let col = match &obj.new.body {
            kpdb_core::plan::NewBody::Table(t) => {
                t.fields.iter().find(|f| f.id == fid)?.db_name.clone()
            }
            _ => return None,
        };
        let attr = &obj
            .class
            .as_ref()?
            .columns
            .iter()
            .find(|(_, c)| *c == col)?
            .0;
        let k = self.code_idx[fi][ci]
            .fields
            .iter()
            .position(|f| &f.attr == attr)?;
        Some((fi, ci, k))
    }

    /// Make option `key` of the code's `Meta` say what the generated model's
    /// says (`None`: the option is absent there, so it is removed).
    fn meta_option(&mut self, id: &str, key: &str) -> Option<()> {
        let (fi, ci) = self.code_class(id)?;
        let (gfi, gci) = self.gen_class(id)?;
        let (code, gen) = (&self.files[fi].text, &self.gen[gfi].text);
        let class = &self.code_idx[fi][ci];
        let want = self.gen_idx[gfi][gci]
            .meta
            .as_ref()
            .and_then(|m| m.assigns.iter().find(|a| a.key == key))
            .map(|a| gen[a.value.clone()].to_string());
        let have = class
            .meta
            .as_ref()
            .and_then(|m| m.assigns.iter().find(|a| a.key == key));
        let edit = match (have, want) {
            (Some(a), Some(w)) if code[a.value.clone()] != w => TextEdit {
                range: a.value.clone(),
                text: w,
            },
            (Some(a), None) => TextEdit {
                range: a.lines.clone(),
                text: String::new(),
            },
            (None, Some(w)) => match &class.meta {
                Some(m) => {
                    let at = m.append_at;
                    TextEdit {
                        range: at..at,
                        text: format!("{}{key} = {w}\n", m.indent),
                    }
                }
                None => {
                    let at = class.lines.end;
                    let i = &class.indent;
                    TextEdit {
                        range: at..at,
                        text: format!("\n{i}class Meta:\n{i}{i}{key} = {w}\n"),
                    }
                }
            },
            _ => return Some(()),
        };
        self.edits[fi].push(edit);
        Some(())
    }

    /// Add, change or remove one entry of `Meta.indexes` / `constraints`,
    /// found by its `name=`. Entries without a name cannot be addressed.
    fn meta_item(&mut self, id: &str, e: &Edit, element: &str) -> bool {
        let (add, remove) = (
            matches!(e, Edit::AddElement { .. }),
            matches!(e, Edit::RemoveElement { .. }),
        );
        let lens = if remove { self.code } else { self.project };
        let name = lens
            .objects
            .get(id)
            .and_then(|o| o.state.elements.get(element))
            .and_then(|a| match a.get("db_name") {
                Some(kpdb_core::merge::Val::Str(s)) => Some(s.clone()),
                _ => None,
            });
        let (Some(name), Some((fi, ci)), Some((gfi, gci))) =
            (name, self.code_class(id), self.gen_class(id))
        else {
            self.not_patched(
                id,
                format!("{}: the constraint has no name to find it by", e.describe()),
            );
            return false;
        };
        let (code, gen) = (&self.files[fi].text, &self.gen[gfi].text);
        let class = &self.code_idx[fi][ci];
        let find = |m: &Option<pyedit::Meta>| {
            m.as_ref().and_then(|m| {
                m.assigns.iter().find_map(|a| {
                    a.items
                        .iter()
                        .position(|i| i.name.as_deref() == Some(name.as_str()))
                        .map(|k| (a.clone(), k))
                })
            })
        };
        let have = find(&class.meta);
        let want = find(&self.gen_idx[gfi][gci].meta);
        let edit = match (have, want) {
            (Some((a, k)), None) if remove => {
                if a.items.len() == 1 {
                    TextEdit {
                        range: a.lines.clone(),
                        text: String::new(),
                    }
                } else if k + 1 < a.items.len() {
                    TextEdit {
                        range: a.items[k].range.start..a.items[k + 1].range.start,
                        text: String::new(),
                    }
                } else {
                    TextEdit {
                        range: a.items[k - 1].range.end..a.items[k].range.end,
                        text: String::new(),
                    }
                }
            }
            (Some((a, k)), Some((ga, gk))) if !add && !remove => {
                let text = gen[ga.items[gk].range.clone()].to_string();
                if code[a.items[k].range.clone()] == text {
                    return false;
                }
                TextEdit {
                    range: a.items[k].range.clone(),
                    text,
                }
            }
            (None, Some((ga, gk))) if add => {
                let text = gen[ga.items[gk].range.clone()].to_string();
                match class
                    .meta
                    .as_ref()
                    .and_then(|m| m.assigns.iter().find(|x| x.key == ga.key))
                {
                    Some(a) => match a.items.last() {
                        Some(last) => TextEdit {
                            range: last.range.end..last.range.end,
                            text: format!(", {text}"),
                        },
                        None => match a.list {
                            Some((open, _)) => TextEdit {
                                range: open..open,
                                text,
                            },
                            None => return false,
                        },
                    },
                    None => match &class.meta {
                        Some(m) => {
                            let at = m.append_at;
                            TextEdit {
                                range: at..at,
                                text: format!("{}{} = [{text}]\n", m.indent, ga.key),
                            }
                        }
                        None => {
                            let at = class.lines.end;
                            let i = &class.indent;
                            TextEdit {
                                range: at..at,
                                text: format!("\n{i}class Meta:\n{i}{i}{} = [{text}]\n", ga.key),
                            }
                        }
                    },
                }
            }
            _ => {
                self.not_patched(
                    id,
                    format!("{}: the constraint was not found in the code", e.describe()),
                );
                return false;
            }
        };
        self.edits[fi].push(edit);
        true
    }

    /// Make the docstring say what the generated model's does.
    fn docstring(&mut self, id: &str) -> Option<()> {
        let (fi, ci) = self.code_class(id)?;
        let (gfi, gci) = self.gen_class(id)?;
        let code = &self.files[fi].text;
        let class = &self.code_idx[fi][ci];
        let want = self.gen_idx[gfi][gci]
            .docstring
            .as_ref()
            .map(|(_, lit)| self.gen[gfi].text[lit.clone()].to_string());
        let edit = match (&class.docstring, want) {
            (Some((_, lit)), Some(w)) if code[lit.clone()] != w => TextEdit {
                range: lit.clone(),
                text: w,
            },
            (Some((stmt, _)), None) => {
                let lines = pyedit::line_start(code, stmt.start)
                    ..pyedit::line_end_incl(code, stmt.end.saturating_sub(1));
                TextEdit {
                    range: lines,
                    text: String::new(),
                }
            }
            (None, Some(w)) => {
                let at = pyedit::line_end_incl(code, class.header_end);
                TextEdit {
                    range: at..at,
                    text: format!("{}{w}\n", class.indent),
                }
            }
            _ => return Some(()),
        };
        self.edits[fi].push(edit);
        Some(())
    }

    /// The edits the Project made to Object `id`, to be carried into its
    /// class in the code.
    pub fn object_edits(&mut self, id: &str, edits: &[Edit]) {
        let Some((fi, ci)) = self.code_class(id) else {
            for e in edits {
                self.not_patched(
                    id,
                    format!(
                        "`{id}` has no model in the code to change ({})",
                        e.describe()
                    ),
                );
            }
            return;
        };
        for e in edits {
            match e {
                Edit::Set { element, attr, .. } if element.starts_with("field:") => {
                    let fid = &element["field:".len()..];
                    match governs(attr) {
                        Some((keys, class)) => {
                            let p = self
                                .fields
                                .entry((self.files[fi].path.clone(), ci, 0, fid.to_string()))
                                .or_default();
                            p.keys.extend(keys.iter().copied());
                            p.class |= class;
                            self.note(id, fi, e);
                        }
                        None => self.not_patched(
                            id,
                            format!("{} has no counterpart in a model", e.describe()),
                        ),
                    }
                }
                Edit::Set { element, .. }
                | Edit::AddElement { element, .. }
                | Edit::RemoveElement { element }
                    if element.starts_with("fk:") =>
                {
                    let from_code = matches!(e, Edit::RemoveElement { .. });
                    let lens = if from_code { self.code } else { self.project };
                    let col = lens
                        .objects
                        .get(id)
                        .and_then(|o| o.state.elements.get(element))
                        .and_then(|a| match a.get("fields") {
                            Some(kpdb_core::merge::Val::List(l)) => l.first().cloned(),
                            _ => None,
                        });
                    match col {
                        Some(fid) => {
                            let p = self
                                .fields
                                .entry((self.files[fi].path.clone(), ci, 0, fid))
                                .or_default();
                            p.relation = true;
                            self.note(id, fi, e);
                        }
                        None => self.not_patched(
                            id,
                            format!("{}: foreign key column not found", e.describe()),
                        ),
                    }
                }
                Edit::Set { element, .. }
                | Edit::AddElement { element, .. }
                | Edit::RemoveElement { element }
                    if element.starts_with("index:")
                        || element.starts_with("unique:")
                        || element.starts_with("check:") =>
                {
                    if self.meta_item(id, e, element) {
                        self.note(id, fi, e);
                    }
                }
                Edit::Set { element, attr, .. } if element.is_empty() && attr == "db_name" => {
                    if self.meta_option(id, "db_table").is_some() {
                        self.note(id, fi, e);
                    }
                }
                Edit::Set { element, attr, .. } if element.is_empty() && attr == "comment" => {
                    let _ = self.docstring(id);
                    let _ = self.meta_option(id, "db_table_comment");
                    self.note(id, fi, e);
                }
                Edit::AddElement { element, .. } if element.starts_with("field:") => {
                    let fid = &element["field:".len()..];
                    let marker = format!("{id}.{fid}");
                    let gen = self.gen_class(id).and_then(|(gfi, gci)| {
                        self.gen_idx[gfi][gci]
                            .fields
                            .iter()
                            .find(|f| f.marker.as_deref() == Some(marker.as_str()))
                            .map(|f| self.gen[gfi].text[f.lines.clone()].to_string())
                    });
                    match gen {
                        Some(line) => {
                            let at = self.code_idx[fi][ci].insert_field_at;
                            self.edits[fi].push(TextEdit {
                                range: at..at,
                                text: line,
                            });
                            self.note(id, fi, e);
                        }
                        None => {
                            self.not_patched(id, format!("{} has no generated field", e.describe()))
                        }
                    }
                }
                Edit::RemoveElement { element } if element.starts_with("field:") => {
                    let fid = &element["field:".len()..];
                    match self.field_of(id, fid) {
                        Some((fi, ci, k)) => {
                            let range = self.code_idx[fi][ci].fields[k].lines.clone();
                            self.edits[fi].push(TextEdit {
                                range,
                                text: String::new(),
                            });
                            self.note(id, fi, e);
                        }
                        None => self.not_patched(
                            id,
                            format!("{}: field not found in the code", e.describe()),
                        ),
                    }
                }
                other => self.not_patched(id, format!("{} is not supported yet", other.describe())),
            }
        }
    }

    /// Turn what was collected into edits.
    pub fn finish(mut self) -> Self {
        let work: Vec<_> = std::mem::take(&mut self.fields).into_iter().collect();
        for ((file, ci, _, fid), patch) in work {
            let Some(fi) = self.files.iter().position(|f| f.path == file) else {
                continue;
            };
            let class = &self.code_idx[fi][ci];
            let Some(id) = self
                .code
                .objects
                .iter()
                .find(|(_, o)| {
                    o.class
                        .as_ref()
                        .is_some_and(|c| c.file == file && c.class == class.name)
                })
                .map(|(id, _)| id.clone())
            else {
                continue;
            };
            match self.field_edits(&id, fi, ci, &fid, &patch) {
                Some(e) => self.edits[fi].extend(e),
                None => self.not_patched(&id, format!("field `{fid}` was not found in the code")),
            }
        }
        self
    }

    fn field_edits(
        &self,
        id: &str,
        fi: usize,
        ci: usize,
        fid: &str,
        patch: &FieldPatch,
    ) -> Option<Vec<TextEdit>> {
        // the code's statement: the field's column, then its attribute
        let obj = self.code.objects.get(id)?;
        let col = match &obj.new.body {
            kpdb_core::plan::NewBody::Table(t) => {
                t.fields.iter().find(|f| f.id == fid)?.db_name.clone()
            }
            _ => return None,
        };
        let attr = &obj
            .class
            .as_ref()?
            .columns
            .iter()
            .find(|(_, c)| *c == col)?
            .0;
        let class = &self.code_idx[fi][ci];
        let code_field = class.fields.iter().find(|f| &f.attr == attr)?;
        // the generated statement
        let (gfi, gci) = self.gen_class(id)?;
        let marker = format!("{id}.{fid}");
        let gen_field = self.gen_idx[gfi][gci]
            .fields
            .iter()
            .find(|f| f.marker.as_deref() == Some(marker.as_str()))?;
        let pinned = (self.pinned)(id, fid);
        let (code_src, gen_src) = (&self.files[fi].text, &self.gen[gfi].text);
        let relation = !patch.relation
            && matches!(
                &code_src[code_field.call.func_tail.clone()],
                "ForeignKey" | "OneToOneField"
            );
        let mut ops = CallOps::default();
        if patch.relation {
            let (ours, theirs) = (code_field.call.positional(), gen_field.call.positional());
            match (ours.first(), theirs.first()) {
                (Some(a), Some(b)) if code_src[a.range.clone()] != gen_src[b.range.clone()] => {
                    ops.set
                        .push((a.range.clone(), gen_src[b.range.clone()].to_string()));
                }
                (Some(a), None) => ops.remove.push(a.range.clone()),
                (None, Some(b)) => ops.first = Some(gen_src[b.range.clone()].to_string()),
                _ => {}
            }
        }
        if (patch.class || patch.relation) && !pinned.class && !relation {
            let want = &gen_src[gen_field.call.func_tail.clone()];
            if want != &code_src[code_field.call.func_tail.clone()] {
                ops.class = Some(want.to_string());
            }
        }
        let mut keys: Vec<&str> = patch.keys.iter().copied().collect();
        if patch.relation {
            keys.extend(RELATION_KWARGS);
            keys.extend(TYPE_KWARGS);
        }
        for key in keys {
            if pinned.kwargs.contains(key) || (relation && TYPE_KWARGS.contains(&key)) {
                continue;
            }
            let ours = code_field.call.kwarg(key);
            let theirs = gen_field.call.kwarg(key);
            match (ours, theirs) {
                (Some(a), Some(b)) => {
                    let want = &gen_src[b.value.clone()];
                    if want != &code_src[a.value.clone()] {
                        ops.set.push((a.value.clone(), want.to_string()));
                    }
                }
                (Some(a), None) => ops.remove.push(a.range.clone()),
                (None, Some(b)) => ops.add.push(format!("{key}={}", &gen_src[b.value.clone()])),
                (None, None) => {}
            }
        }
        Some(ops.edits(&code_field.call, &code_field_args(&code_field.call, &ops)))
    }
}

fn code_field_args(call: &Call, ops: &CallOps) -> Vec<bool> {
    call.args
        .iter()
        .map(|a| ops.remove.iter().any(|r| r == &a.range))
        .collect()
}

/// Edits of one call.
#[derive(Default)]
struct CallOps {
    class: Option<String>,
    /// A first positional argument to insert.
    first: Option<String>,
    set: Vec<(Range<usize>, String)>,
    remove: Vec<Range<usize>>,
    add: Vec<String>,
}

impl CallOps {
    fn edits(&self, call: &Call, removed: &[bool]) -> Vec<TextEdit> {
        let mut out = Vec::new();
        if let Some(c) = &self.class {
            out.push(TextEdit {
                range: call.func_tail.clone(),
                text: c.clone(),
            });
        }
        for (r, t) in &self.set {
            out.push(TextEdit {
                range: r.clone(),
                text: t.clone(),
            });
        }
        // removals, a run of neighbours at a time
        let args = &call.args;
        let mut i = 0;
        while i < args.len() {
            if !removed[i] {
                i += 1;
                continue;
            }
            let mut j = i;
            while j + 1 < args.len() && removed[j + 1] {
                j += 1;
            }
            let range = if i > 0 {
                args[i - 1].range.end..args[j].range.end
            } else if j + 1 < args.len() {
                args[i].range.start..args[j + 1].range.start
            } else {
                args[i].range.start..args[j].range.end
            };
            out.push(TextEdit {
                range,
                text: String::new(),
            });
            i = j + 1;
        }
        if let Some(f) = &self.first {
            let at = call.open;
            let more = !args.is_empty();
            out.push(TextEdit {
                range: at..at,
                text: if more { format!("{f}, ") } else { f.clone() },
            });
        }
        if !self.add.is_empty() {
            let kept = removed.iter().any(|r| !r);
            let at = args.last().map_or(call.open, |a| a.range.end);
            let joined = self.add.join(", ");
            out.push(TextEdit {
                range: at..at,
                text: if kept { format!(", {joined}") } else { joined },
            });
        }
        out
    }
}

/// Whether `text` still parses; patched code that does not is never written.
pub(crate) fn parses(text: &str) -> bool {
    pyedit::parses(text)
}
