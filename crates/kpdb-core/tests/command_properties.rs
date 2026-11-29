//! Property tests: whatever sequence of commands is applied (accepted or
//! rejected), undoing everything restores every file byte for byte, redoing
//! restores the edited bytes, and a save/undo/save round trip restores the
//! files on disk. Rejected commands never change anything.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::{
    AddField, AddTable, Command, DeleteField, DeleteTable, EditField, EditTable, FieldEdit,
    Session, TableEdit,
};
use proptest::prelude::*;

static N: AtomicU32 = AtomicU32::new(0);

/// Fixtures with hand-written comments, odd spacing, a missing final newline.
const SINGLE: &str = r#"format_version = 1 # version
name   =  "shop"

# groups first
[groups.sales]
display_name = "Sales"

[groups.billing]

# Customers.
[tables.customer]
display_name = "Customer"   # shown
primary_key = ["id"]
group = "sales"

[tables.customer.fields.id]
type = "integer" # key
identity = true

[tables.invoice]
group = "billing"
[tables.invoice.fields.id]
type="integer"

[views.recent]
definition = "select 1""#;

const MANIFEST: &str = "format_version = 1\n\n[order]\ntables = [\"customer\", \"t1\"]\n\n# root table\n[tables.t1]\ncomment = \"hi\" # c\n";
const SALES: &str = "display_name = \"Sales\"\n\n[tables.customer]\nprimary_key = [\"id\"]\n\n[tables.customer.fields.id]\ntype = \"integer\" # key\n";
const BILLING: &str = "# empty group\ndisplay_name = \"Billing\"";

fn make(files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-prop-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    for (name, content) in files {
        let p = dir.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
    dir
}

fn fixture(split: bool) -> PathBuf {
    if split {
        make(&[
            ("kpdb.toml", MANIFEST),
            ("sales/group.toml", SALES),
            ("billing/group.toml", BILLING),
        ])
    } else {
        make(&[("kpdb.toml", SINGLE)])
    }
}

const TABLES: [&str; 4] = ["customer", "invoice", "t1", "t2"];
const FIELDS: [&str; 3] = ["id", "a", "b"];
const GROUPS: [Option<&str>; 3] = [None, Some("sales"), Some("billing")];

#[derive(Debug, Clone)]
enum Op {
    AddTable(usize, usize, Option<String>),
    EditTable(usize, u8),
    DeleteTable(usize),
    AddField(usize, usize, u8),
    EditField(usize, usize, u8),
    DeleteField(usize, usize),
}

fn op() -> impl Strategy<Value = Op> {
    let t = 0..TABLES.len();
    let f = 0..FIELDS.len();
    prop_oneof![
        (
            t.clone(),
            0..GROUPS.len(),
            proptest::option::of("[A-Za-z ]{1,8}")
        )
            .prop_map(|(a, b, c)| Op::AddTable(a, b, c)),
        (t.clone(), 0..4u8).prop_map(|(a, b)| Op::EditTable(a, b)),
        t.clone().prop_map(Op::DeleteTable),
        (t.clone(), f.clone(), 0..3u8).prop_map(|(a, b, c)| Op::AddField(a, b, c)),
        (t.clone(), f.clone(), 0..5u8).prop_map(|(a, b, c)| Op::EditField(a, b, c)),
        (t, f).prop_map(|(a, b)| Op::DeleteField(a, b)),
    ]
}

impl Op {
    fn command(&self) -> Box<dyn Command> {
        let table = |i: usize| TABLES[i].to_string();
        let field = |i: usize| FIELDS[i].to_string();
        match self {
            Op::AddTable(t, g, db) => Box::new(AddTable {
                id: db.is_none().then(|| table(*t)),
                group: GROUPS[*g].map(String::from),
                db_name: db.clone(),
                display_name: None,
            }),
            Op::EditTable(t, e) => Box::new(EditTable {
                id: table(*t),
                edits: vec![match e {
                    0 => TableEdit::DisplayName(Some("Name \"q\"".into())),
                    1 => TableEdit::DisplayName(None),
                    2 => TableEdit::Comment(Some("multi\nline".into())),
                    _ => TableEdit::DbName(Some("db".into())),
                }],
            }),
            Op::DeleteTable(t) => Box::new(DeleteTable { id: table(*t) }),
            Op::AddField(t, f, k) => Box::new(AddField {
                table: table(*t),
                id: field(*f),
                ty: ["integer", "string", "uuid"][*k as usize].into(),
                edits: vec![FieldEdit::Nullable(*k == 1), FieldEdit::Length(Some(10))],
            }),
            Op::EditField(t, f, k) => Box::new(EditField {
                table: table(*t),
                id: field(*f),
                edits: vec![match k {
                    0 => FieldEdit::Type("string".into()),
                    1 => FieldEdit::Nullable(true),
                    2 => FieldEdit::Nullable(false),
                    3 => FieldEdit::Comment(Some("c".into())),
                    _ => FieldEdit::Length(None),
                }],
            }),
            Op::DeleteField(t, f) => Box::new(DeleteField {
                table: table(*t),
                id: field(*f),
            }),
        }
    }
}

fn snapshot(s: &Session, names: &[&str]) -> BTreeMap<String, Option<String>> {
    names
        .iter()
        .map(|n| (n.to_string(), s.file_text(n).map(String::from)))
        .collect()
}

const FILES: [&str; 3] = ["kpdb.toml", "sales/group.toml", "billing/group.toml"];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn apply_then_inverse_restores_every_file_byte_for_byte(
        split in any::<bool>(),
        ops in proptest::collection::vec(op(), 1..12),
    ) {
        let dir = fixture(split);
        let mut s = Session::open(&dir).unwrap();
        let original = snapshot(&s, &FILES);
        let mut states = vec![original.clone()];
        for o in &ops {
            let before = snapshot(&s, &FILES);
            let result = s.apply(o.command().as_ref());
            let after = snapshot(&s, &FILES);
            match result {
                Err(_) => prop_assert_eq!(&before, &after, "rejected command changed files"),
                Ok(_) => {
                    if before != after {
                        states.push(after);
                        // inverse of this one step restores the previous bytes
                        s.undo().unwrap();
                        prop_assert_eq!(snapshot(&s, &FILES), before);
                        s.redo().unwrap();
                    }
                }
            }
            // no accepted edit leaves a new error behind
            prop_assert!(
                !s.diagnostics().iter().any(|d| d.is_error()),
                "{:?}", s.diagnostics()
            );
        }
        let edited = snapshot(&s, &FILES);
        // walk back through every recorded state, then forward again
        for expected in states.iter().rev().skip(1) {
            prop_assert!(s.undo().unwrap());
            prop_assert_eq!(&snapshot(&s, &FILES), expected);
        }
        prop_assert!(!s.undo().unwrap());
        prop_assert_eq!(&snapshot(&s, &FILES), &original);
        while s.redo().unwrap() {}
        prop_assert_eq!(&snapshot(&s, &FILES), &edited);

        // the edited text is a valid Project on disk; undoing and saving
        // restores the original files exactly
        s.save().unwrap();
        let reopened = kpdb_core::open(&dir);
        prop_assert!(!reopened.has_errors(), "{:?}", reopened.diagnostics);
        while s.undo().unwrap() {}
        s.save().unwrap();
        for (name, text) in &original {
            let on_disk = fs::read_to_string(dir.join(name)).ok();
            prop_assert_eq!(&on_disk, text);
        }
    }
}
