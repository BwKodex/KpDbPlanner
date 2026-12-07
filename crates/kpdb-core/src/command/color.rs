//! Colour commands: a Group's own colour, and a per-Layout override.

use indexmap::IndexMap;
use toml_edit::Value;

use super::edit::{diag, set_value, table_at_mut, unsupported};
use super::layout::{entry_mut, layout_doc, locate};
use super::{codes as cmd_codes, Command, Tx};
use crate::color::{self, codes};
use crate::diagnostic::Diagnostic;
use crate::model::Group;

fn check_color(color: &Option<String>) -> Result<(), Diagnostic> {
    match color.as_deref().map(color::parse) {
        Some(Err(msg)) => Err(diag(codes::INVALID_GROUP_COLOR, msg, None)),
        _ => Ok(()),
    }
}

/// The Ids from the top level down to Group `id`.
fn chain(groups: &IndexMap<String, Group>, id: &str, out: &mut Vec<String>) -> bool {
    for (gid, g) in groups {
        out.push(gid.clone());
        if gid == id || chain(&g.groups, id, out) {
            return true;
        }
        out.pop();
    }
    false
}

/// Set a Group's own colour (`None` removes it, so the Group inherits its
/// parent's again). The colour is a palette name, `#rrggbb` or `hsl(...)`;
/// anything else is rejected. It is written to the Group's table in the
/// manifest, or to its `group.toml` in a split Project.
#[derive(Debug, Clone)]
pub struct SetGroupColor {
    pub group: String,
    pub color: Option<String>,
}

impl SetGroupColor {
    pub fn new(group: &str, color: Option<&str>) -> Self {
        SetGroupColor {
            group: group.into(),
            color: color.map(String::from),
        }
    }
}

impl Command for SetGroupColor {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        check_color(&self.color)?;
        let mut path = Vec::new();
        if !chain(&tx.project().manifest.groups, &self.group, &mut path) {
            return Err(diag(
                cmd_codes::NOT_FOUND,
                format!("no Group with Id `{}`", self.group),
                Some(self.group.clone()),
            ));
        }
        let (file, table_path): (String, Vec<&str>) = if tx.is_split() {
            (tx.group_file(Some(&self.group))?, Vec::new())
        } else {
            let p = path.iter().flat_map(|g| ["groups", g.as_str()]).collect();
            (tx.manifest_file().to_string(), p)
        };
        let t = table_at_mut(tx.doc_at(&file, &table_path)?, &table_path)
            .ok_or_else(|| unsupported(&format!("Group `{}`", self.group)))?;
        match &self.color {
            Some(c) => set_value(t, "color", Value::from(c.as_str())),
            None => {
                t.remove("color");
            }
        }
        Ok(vec![self.group.clone()])
    }
}

/// Override the colour of a Group or Object in one Layout (`None` removes
/// the override). Only that Layout's file changes; the file and the entry
/// are created when missing, and an entry left empty is removed.
#[derive(Debug, Clone)]
pub struct SetLayoutColor {
    pub layout: String,
    pub id: String,
    pub color: Option<String>,
}

impl SetLayoutColor {
    pub fn new(layout: &str, id: &str, color: Option<&str>) -> Self {
        SetLayoutColor {
            layout: layout.into(),
            id: id.into(),
            color: color.map(String::from),
        }
    }
}

impl Command for SetLayoutColor {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        check_color(&self.color)?;
        locate(tx, &self.id)?;
        let doc = layout_doc(tx, &self.layout)?;
        match &self.color {
            Some(c) => set_value(entry_mut(doc, &self.id)?, "color", Value::from(c.as_str())),
            None => {
                let Some(entries) = table_at_mut(doc, &["entries"]) else {
                    return Ok(vec![self.id.clone()]);
                };
                if let Some(e) = entries.get_mut(&self.id).and_then(|e| e.as_table_mut()) {
                    e.remove("color");
                    if e.is_empty() {
                        entries.remove(&self.id);
                    }
                }
            }
        }
        Ok(vec![self.id.clone()])
    }
}

/// Set the text colour of a Group or Object in one Layout by hand (`None`
/// removes it, so the colour is chosen automatically again).
#[derive(Debug, Clone)]
pub struct SetLayoutTextColor {
    pub layout: String,
    pub id: String,
    pub color: Option<String>,
}

impl SetLayoutTextColor {
    pub fn new(layout: &str, id: &str, color: Option<&str>) -> Self {
        SetLayoutTextColor {
            layout: layout.into(),
            id: id.into(),
            color: color.map(String::from),
        }
    }
}

impl Command for SetLayoutTextColor {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        check_color(&self.color)?;
        locate(tx, &self.id)?;
        let doc = layout_doc(tx, &self.layout)?;
        match &self.color {
            Some(c) => set_value(
                entry_mut(doc, &self.id)?,
                "text_color",
                Value::from(c.as_str()),
            ),
            None => {
                let Some(entries) = table_at_mut(doc, &["entries"]) else {
                    return Ok(vec![self.id.clone()]);
                };
                if let Some(e) = entries.get_mut(&self.id).and_then(|e| e.as_table_mut()) {
                    e.remove("text_color");
                    if e.is_empty() {
                        entries.remove(&self.id);
                    }
                }
            }
        }
        Ok(vec![self.id.clone()])
    }
}
