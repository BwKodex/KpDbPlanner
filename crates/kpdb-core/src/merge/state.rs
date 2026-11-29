//! Object states: the flattened, comparable form of an Object.

use std::collections::BTreeMap;

use super::{Attrs, Val};
use crate::plan::{NewBody, NewDefault, NewField, NewObject};

/// An Object as elements of attributes (see the module docs). Equality
/// compares everything a Source can supply.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ObjectState {
    /// Element key to its attributes. The Object itself is `""`.
    pub elements: BTreeMap<String, Attrs>,
}

impl ObjectState {
    pub fn set(&mut self, element: &str, attr: &str, v: Val) {
        self.elements
            .entry(element.to_string())
            .or_default()
            .insert(attr.to_string(), v);
    }

    /// Make sure an element exists even with no attributes.
    pub fn element(&mut self, element: &str) -> &mut Attrs {
        self.elements.entry(element.to_string()).or_default()
    }
}

fn opt_str(s: &mut Attrs, k: &str, v: &Option<String>) {
    if let Some(v) = v {
        s.insert(k.to_string(), Val::Str(v.clone()));
    }
}

fn opt_n(s: &mut Attrs, k: &str, v: Option<u32>) {
    if let Some(v) = v {
        s.insert(k.to_string(), Val::Int(i64::from(v)));
    }
}

fn field(f: &NewField, dialect: &str) -> Attrs {
    let mut a = Attrs::new();
    a.insert("type".into(), Val::Str(f.ty.clone()));
    opt_n(&mut a, "bits", f.bits);
    opt_n(&mut a, "length", f.length);
    opt_n(&mut a, "precision", f.precision);
    opt_n(&mut a, "scale", f.scale);
    if let Some(t) = f.timezone {
        a.insert("timezone".into(), Val::Bool(t));
    }
    opt_str(&mut a, "enum", &f.enum_ref);
    if f.nullable {
        a.insert("nullable".into(), Val::Bool(true));
    }
    if f.identity {
        a.insert("identity".into(), Val::Bool(true));
    }
    opt_str(&mut a, "db_name", &Some(f.db_name.clone()));
    opt_str(&mut a, "comment", &f.comment);
    if let Some(n) = &f.native {
        a.insert(format!("native.{dialect}"), Val::Str(n.clone()));
    }
    match &f.default {
        Some(NewDefault::Value { value }) => {
            use crate::model::Literal;
            a.insert(
                "default.value".into(),
                match value {
                    Literal::Bool(b) => Val::Bool(*b),
                    Literal::Int(i) => Val::Int(*i),
                    Literal::Float(x) => Val::Float(*x),
                    Literal::Str(s) => Val::Str(s.clone()),
                },
            );
        }
        Some(NewDefault::Expression { expression }) => {
            a.insert("default.expression".into(), Val::Str(expression.clone()));
        }
        Some(NewDefault::Sequence { sequence }) => {
            a.insert("default.sequence".into(), Val::Str(sequence.clone()));
        }
        None => {}
    }
    a
}

/// The state of an Object as an import (or sync) would create it. `dialect`
/// names the Dialect native types are stored under.
pub fn state_of(o: &NewObject, dialect: &str) -> ObjectState {
    let mut st = ObjectState::default();
    st.set("", "db_name", Val::Str(o.db_name.clone()));
    if let Some(c) = &o.comment {
        st.set("", "comment", Val::Str(c.clone()));
    }
    match &o.body {
        NewBody::Table(t) => {
            if !t.primary_key.is_empty() {
                st.set("", "primary_key", Val::List(t.primary_key.clone()));
            }
            for f in &t.fields {
                st.elements
                    .insert(format!("field:{}", f.id), field(f, dialect));
            }
            for k in &t.unique {
                let a = st.element(&format!("unique:{}", k.id));
                a.insert("fields".into(), Val::List(k.fields.clone()));
                opt_str(a, "db_name", &k.db_name);
            }
            for k in &t.indexes {
                let a = st.element(&format!("index:{}", k.id));
                a.insert("fields".into(), Val::List(k.fields.clone()));
                if k.unique {
                    a.insert("unique".into(), Val::Bool(true));
                }
                opt_str(a, "db_name", &k.db_name);
            }
            for k in &t.checks {
                let a = st.element(&format!("check:{}", k.id));
                a.insert("expression".into(), Val::Str(k.expression.clone()));
                opt_str(a, "db_name", &k.db_name);
            }
            for k in &t.foreign_keys {
                let a = st.element(&format!("fk:{}", k.id));
                a.insert("fields".into(), Val::List(k.fields.clone()));
                a.insert("references".into(), Val::Str(k.references.clone()));
                if !k.references_fields.is_empty() {
                    a.insert(
                        "references_fields".into(),
                        Val::List(k.references_fields.clone()),
                    );
                }
                opt_str(a, "on_delete", &k.on_delete);
                opt_str(a, "on_update", &k.on_update);
                opt_str(a, "db_name", &k.db_name);
            }
        }
        NewBody::View {
            definition,
            depends_on,
        } => {
            if let Some(d) = definition {
                st.set("", "definition", Val::Str(d.clone()));
            }
            if !depends_on.is_empty() {
                st.set("", "depends_on", Val::List(depends_on.clone()));
            }
        }
        NewBody::Enum { values } => {
            let mut used: Vec<String> = Vec::new();
            for label in values {
                let base = crate::command::slugify(label);
                let mut key = base.clone();
                let mut n = 2;
                while used.contains(&key) {
                    key = format!("{base}_{n}");
                    n += 1;
                }
                used.push(key.clone());
                st.set(&format!("value:{key}"), "value", Val::Str(label.clone()));
            }
        }
        NewBody::Sequence {
            start,
            increment,
            min_value,
            max_value,
            cycle,
        } => {
            for (k, v) in [
                ("start", start),
                ("increment", increment),
                ("min_value", min_value),
                ("max_value", max_value),
            ] {
                if let Some(v) = v {
                    st.set("", k, Val::Int(*v));
                }
            }
            if let Some(c) = cycle {
                st.set("", "cycle", Val::Bool(*c));
            }
        }
    }
    st
}
