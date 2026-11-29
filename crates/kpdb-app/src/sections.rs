//! Manifest sections for import Sources (`[sources.<name>]`) and export
//! Targets (`[targets.<name>]`), edited through the command layer so each
//! change is validated, undoable and format-preserving like any other edit
//! (#48). Hand-written comments and ordering around the section survive.
//!
//! Codes (KP1630-KP1639): `KP1630` a Source or Target is not acceptable
//! (name, kind, dialect), `KP1631` a Source's `connection` is not a plain
//! connection name (a URL or password must never be written into a
//! Project), `KP1632` a Target's settings are not TOML.

use kpdb_core::command::{Command, Tx};
use kpdb_core::Diagnostic;
use toml_edit::{DocumentMut, Item, Table};

use crate::core::error;
use crate::dto::*;
use crate::dto_plan::*;
use crate::AppCore;

pub const BAD_SECTION: &str = "KP1630";
pub const SECRET_IN_SECTION: &str = "KP1631";
pub const BAD_TARGET_TOML: &str = "KP1632";

/// Source kinds the importers know.
pub const SOURCE_KINDS: &[&str] = &["ddl", "database", "django", "ef"];

fn simple_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn array(items: &[String]) -> toml_edit::Array {
    items.iter().map(String::as_str).collect()
}

fn source_table(s: &SourceInput) -> Table {
    let mut t = Table::new();
    t["kind"] = toml_edit::value(s.kind.as_str());
    t["dialect"] = toml_edit::value(s.dialect.as_str());
    if let Some(p) = s.path.as_deref().filter(|p| !p.is_empty()) {
        t["path"] = toml_edit::value(p);
    }
    if let Some(c) = s.connection.as_deref().filter(|c| !c.is_empty()) {
        t["connection"] = toml_edit::value(c);
    }
    if !s.include.is_empty() {
        t["include"] = toml_edit::value(array(&s.include));
    }
    if !s.exclude.is_empty() {
        t["exclude"] = toml_edit::value(array(&s.exclude));
    }
    t
}

/// Replace (or create) `[section.name]` with `body`; `None` removes it.
struct SetSection {
    section: &'static str,
    name: String,
    body: Option<Table>,
}

impl Command for SetSection {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let manifest = tx.manifest_file().to_string();
        let doc = tx.doc_at(&manifest, &[self.section, &self.name])?;
        let root = doc.as_table_mut();
        match &self.body {
            None => {
                if let Some(sec) = root.get_mut(self.section).and_then(Item::as_table_mut) {
                    sec.remove(&self.name);
                    if sec.is_empty() {
                        root.remove(self.section);
                    }
                }
            }
            Some(body) => {
                if root
                    .get(self.section)
                    .map_or(true, |i| i.as_table().is_none())
                {
                    let mut sec = Table::new();
                    sec.set_implicit(true);
                    root.insert(self.section, Item::Table(sec));
                }
                let sec = root
                    .get_mut(self.section)
                    .and_then(Item::as_table_mut)
                    .expect("just ensured");
                match sec.get_mut(&self.name).and_then(Item::as_table_mut) {
                    // keep the table's place and comments, replace its keys
                    Some(existing) => {
                        existing.clear();
                        for (k, v) in body.iter() {
                            existing.insert(k, v.clone());
                        }
                    }
                    None => {
                        sec.insert(&self.name, Item::Table(body.clone()));
                    }
                }
            }
        }
        Ok(Vec::new())
    }
}

fn str_list(t: &Table, key: &str) -> Vec<String> {
    t.get(key)
        .and_then(Item::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn opt_str(t: &Table, key: &str) -> Option<String> {
    t.get(key).and_then(Item::as_str).map(String::from)
}

impl AppCore {
    fn set_section(&self, cmd: SetSection) -> Result<ChangeEvent, CommandError> {
        self.with(|s| {
            let applied = s.apply(&cmd).map_err(Self::rejected)?;
            Ok(self.event(s, applied.changed_ids, false))
        })?
    }

    /// The Sources and Targets of the manifest, as the editors show them.
    pub fn manifest_sections(&self) -> Result<ManifestSections, CommandError> {
        self.with(|s| {
            let text = s.file_text(s.manifest_path()).unwrap_or_default();
            let doc: DocumentMut = text.parse().unwrap_or_default();
            let table = |name: &str| doc.get(name).and_then(Item::as_table).cloned();
            let sources = table("sources")
                .map(|t| {
                    t.iter()
                        .filter_map(|(name, item)| {
                            let t = item.as_table()?;
                            Some(SourceDto {
                                name: name.to_string(),
                                kind: opt_str(t, "kind").unwrap_or_default(),
                                dialect: opt_str(t, "dialect").unwrap_or_default(),
                                path: opt_str(t, "path"),
                                connection: opt_str(t, "connection"),
                                include: str_list(t, "include"),
                                exclude: str_list(t, "exclude"),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let targets = table("targets")
                .map(|t| {
                    t.iter()
                        .filter_map(|(name, item)| {
                            let t = item.as_table()?;
                            let mut body = t.clone();
                            body.decor_mut().clear();
                            Some(TargetDto {
                                name: name.to_string(),
                                toml: body.to_string(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            ManifestSections { sources, targets }
        })
    }

    /// Add or replace `[sources.<name>]`.
    pub fn set_source(&self, source: SourceInput) -> Result<ChangeEvent, CommandError> {
        if !simple_name(&source.name) {
            return Err(error(
                BAD_SECTION,
                &format!(
                    "source name `{}` must use lowercase letters, digits, `_` and `-` (it names the Baseline file)",
                    source.name
                ),
            ));
        }
        if !SOURCE_KINDS.contains(&source.kind.as_str()) {
            return Err(error(
                BAD_SECTION,
                &format!(
                    "source kind `{}` is not one of {}",
                    source.kind,
                    SOURCE_KINDS.join(", ")
                ),
            ));
        }
        if source.dialect.trim().is_empty() {
            return Err(error(BAD_SECTION, "a source needs a dialect"));
        }
        if let Some(c) = source.connection.as_deref().filter(|c| !c.is_empty()) {
            if !simple_name(c) {
                return Err(error(
                    SECRET_IN_SECTION,
                    "a source names a saved connection; a URL, host or password is never written into a Project",
                ));
            }
        }
        self.set_section(SetSection {
            section: "sources",
            name: source.name.clone(),
            body: Some(source_table(&source)),
        })
    }

    pub fn remove_source(&self, name: &str) -> Result<ChangeEvent, CommandError> {
        self.set_section(SetSection {
            section: "sources",
            name: name.into(),
            body: None,
        })
    }

    /// Add or replace `[targets.<name>]`; `toml` holds the section's keys.
    pub fn set_target(&self, name: &str, toml: &str) -> Result<ChangeEvent, CommandError> {
        if !simple_name(name) {
            return Err(error(
                BAD_SECTION,
                &format!("target name `{name}` must use lowercase letters, digits, `_` and `-`"),
            ));
        }
        let doc: DocumentMut = toml
            .parse()
            .map_err(|e: toml_edit::TomlError| error(BAD_TARGET_TOML, &e.to_string()))?;
        self.set_section(SetSection {
            section: "targets",
            name: name.into(),
            body: Some(doc.as_table().clone()),
        })
    }

    pub fn remove_target(&self, name: &str) -> Result<ChangeEvent, CommandError> {
        self.set_section(SetSection {
            section: "targets",
            name: name.into(),
            body: None,
        })
    }
}
