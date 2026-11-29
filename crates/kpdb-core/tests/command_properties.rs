//! Property tests: whatever sequence of commands is applied (accepted or
//! rejected), undoing everything restores every file byte for byte, redoing
//! restores the edited bytes, and a save/undo/save round trip restores the
//! files on disk. Rejected commands never change anything.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::{
    AddCheck, AddField, AddForeignKey, AddGroup, AddIndex, AddObject, AddTable, AddUnique,
    BulkDeleteObjects, BulkEditFields, BulkEditObjects, BulkMoveObjects, Command, ConstraintKind,
    DeleteConstraint, DeleteEnumValue, DeleteField, DeleteGroup, DeleteObject, DeleteTable,
    EditField, EditForeignKey, EditGroup, EditObject, EditTable, FieldEdit, GroupContents,
    GroupEdit, MoveObject, ObjectAttr, Session, SetEnumValue, SetPrimaryKey, TableEdit,
};
use kpdb_core::model::ObjectKind;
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

[tables.customer.indexes.c1]
fields = ["id"]

[tables.invoice.foreign_keys.c2]
fields = ["id"]
references = "customer"

[enums.e1.values.a]
[enums.e1.values.b]

[views.recent]
definition = "select 1""#;

const MANIFEST: &str = "format_version = 1\n\n[order]\ntables = [\"customer\", \"t1\"]\n\n# root table\n[tables.t1]\ncomment = \"hi\" # c\n";
const SALES: &str = "display_name = \"Sales\"\n\n[tables.customer]\nprimary_key = [\"id\"]\n\n[tables.customer.fields.id]\ntype = \"integer\" # key\n\n[tables.customer.indexes.c1]\nfields = [\"id\"]\n\n[enums.e1.values.a]\n[enums.e1.values.b]\n";
const BILLING: &str = "# empty group\ndisplay_name = \"Billing\"\n\n[tables.invoice.fields.id]\ntype = \"integer\"\n\n[tables.invoice.foreign_keys.c2]\nfields = [\"id\"]\nreferences = \"customer\"";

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
const GROUPS: [Option<&str>; 5] = [None, Some("sales"), Some("billing"), Some("g1"), Some("g2")];
const GROUP_IDS: [&str; 4] = ["sales", "billing", "g1", "g2"];
/// Tables first, then other Objects.
const OBJECTS: [&str; 8] = [
    "customer", "invoice", "t1", "t2", "recent", "v1", "e1", "q1",
];
const CIDS: [&str; 2] = ["c1", "c2"];

#[derive(Debug, Clone)]
enum Op {
    AddTable(usize, usize, Option<String>),
    EditTable(usize, u8),
    DeleteTable(usize),
    AddField(usize, usize, u8),
    EditField(usize, usize, u8),
    DeleteField(usize, usize),
    // constraints (#25)
    AddIndex(usize, usize, usize, bool),
    AddUnique(usize, usize, usize),
    AddCheck(usize, usize),
    SetPk(usize, usize),
    DelConstraint(usize, u8, usize),
    AddFk(usize, usize, usize, usize, bool),
    EditFk(usize, usize, u8),
    // Objects
    AddObject(u8, usize, usize),
    EditObject(usize, u8),
    DeleteObject(usize, bool),
    SetEnumValue(u8),
    DeleteEnumValue(u8),
    MoveObject(usize, usize),
    // Groups
    AddGroup(usize, Option<usize>),
    EditGroup(usize, u8),
    DeleteGroup(usize, u8),
    // bulk
    BulkEditFields(Vec<(usize, usize)>, u8),
    BulkEditObjects(Vec<usize>),
    BulkMove(Vec<usize>, usize),
    BulkDelete(Vec<usize>, bool),
}

fn op() -> impl Strategy<Value = Op> {
    let t = 0..TABLES.len();
    let f = 0..FIELDS.len();
    let o = 0..OBJECTS.len();
    let g = 0..GROUPS.len();
    let gi = 0..GROUP_IDS.len();
    let c = 0..CIDS.len();
    let arms: Vec<BoxedStrategy<Op>> = vec![
        (
            t.clone(),
            0..GROUPS.len(),
            proptest::option::of("[A-Za-z ]{1,8}"),
        )
            .prop_map(|(a, b, c)| Op::AddTable(a, b, c))
            .boxed(),
        (t.clone(), 0..4u8)
            .prop_map(|(a, b)| Op::EditTable(a, b))
            .boxed(),
        t.clone().prop_map(Op::DeleteTable).boxed(),
        (t.clone(), f.clone(), 0..3u8)
            .prop_map(|(a, b, c)| Op::AddField(a, b, c))
            .boxed(),
        (t.clone(), f.clone(), 0..5u8)
            .prop_map(|(a, b, c)| Op::EditField(a, b, c))
            .boxed(),
        (t.clone(), f.clone())
            .prop_map(|(a, b)| Op::DeleteField(a, b))
            .boxed(),
        (t.clone(), f.clone(), c.clone(), any::<bool>())
            .prop_map(|(a, b, c, d)| Op::AddIndex(a, b, c, d))
            .boxed(),
        (t.clone(), f.clone(), c.clone())
            .prop_map(|(a, b, c)| Op::AddUnique(a, b, c))
            .boxed(),
        (t.clone(), c.clone())
            .prop_map(|(a, b)| Op::AddCheck(a, b))
            .boxed(),
        (t.clone(), f.clone())
            .prop_map(|(a, b)| Op::SetPk(a, b))
            .boxed(),
        (t.clone(), 0..4u8, c.clone())
            .prop_map(|(a, b, c)| Op::DelConstraint(a, b, c))
            .boxed(),
        (t.clone(), t.clone(), f.clone(), c.clone(), any::<bool>())
            .prop_map(|(a, b, c, d, e)| Op::AddFk(a, b, c, d, e))
            .boxed(),
        (t.clone(), c.clone(), 0..3u8)
            .prop_map(|(a, b, c)| Op::EditFk(a, b, c))
            .boxed(),
        (0..5u8, 4..OBJECTS.len(), g.clone())
            .prop_map(|(a, b, c)| Op::AddObject(a, b, c))
            .boxed(),
        (o.clone(), 0..4u8)
            .prop_map(|(a, b)| Op::EditObject(a, b))
            .boxed(),
        (o.clone(), any::<bool>())
            .prop_map(|(a, b)| Op::DeleteObject(a, b))
            .boxed(),
        (0..3u8).prop_map(Op::SetEnumValue).boxed(),
        (0..3u8).prop_map(Op::DeleteEnumValue).boxed(),
        (o.clone(), g.clone())
            .prop_map(|(a, b)| Op::MoveObject(a, b))
            .boxed(),
        (gi.clone(), proptest::option::of(0..GROUP_IDS.len()))
            .prop_map(|(a, b)| Op::AddGroup(a, b))
            .boxed(),
        (gi.clone(), 0..3u8)
            .prop_map(|(a, b)| Op::EditGroup(a, b))
            .boxed(),
        (gi, 0..3u8)
            .prop_map(|(a, b)| Op::DeleteGroup(a, b))
            .boxed(),
        (proptest::collection::vec((t, f), 1..4), 0..3u8)
            .prop_map(|(a, b)| Op::BulkEditFields(a, b))
            .boxed(),
        proptest::collection::vec(o.clone(), 1..4)
            .prop_map(Op::BulkEditObjects)
            .boxed(),
        (proptest::collection::vec(o.clone(), 1..4), g)
            .prop_map(|(a, b)| Op::BulkMove(a, b))
            .boxed(),
        (proptest::collection::vec(o, 1..4), any::<bool>())
            .prop_map(|(a, b)| Op::BulkDelete(a, b))
            .boxed(),
    ];
    proptest::strategy::Union::new(arms)
}

impl Op {
    fn command(&self) -> Box<dyn Command> {
        let table = |i: usize| TABLES[i].to_string();
        let field = |i: usize| FIELDS[i].to_string();
        let object = |i: usize| OBJECTS[i].to_string();
        let group = |i: usize| GROUPS[i].map(String::from);
        let cid = |i: usize| CIDS[i].to_string();
        match self {
            Op::AddTable(t, g, db) => Box::new(AddTable {
                id: db.is_none().then(|| table(*t)),
                group: group(*g),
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
            Op::AddIndex(t, f, c, u) => Box::new(AddIndex {
                table: table(*t),
                id: cid(*c),
                fields: vec![field(*f)],
                unique: *u,
                db_name: None,
            }),
            Op::AddUnique(t, f, c) => Box::new(AddUnique {
                table: table(*t),
                id: cid(*c),
                fields: vec![field(*f)],
                db_name: Some("UQ".into()),
            }),
            Op::AddCheck(t, c) => Box::new(AddCheck {
                table: table(*t),
                id: cid(*c),
                expression: "1 = 1".into(),
                db_name: None,
            }),
            Op::SetPk(t, f) => Box::new(SetPrimaryKey {
                table: table(*t),
                fields: vec![field(*f)],
            }),
            Op::DelConstraint(t, k, c) => Box::new(DeleteConstraint {
                table: table(*t),
                kind: [
                    ConstraintKind::Unique,
                    ConstraintKind::Index,
                    ConstraintKind::Check,
                    ConstraintKind::ForeignKey,
                ][*k as usize],
                id: cid(*c),
            }),
            Op::AddFk(t, r, f, c, create) => Box::new(AddForeignKey {
                table: table(*t),
                id: cid(*c),
                fields: vec![field(*f)],
                references: table(*r),
                references_fields: vec![],
                on_delete: Some("cascade".into()),
                on_update: None,
                db_name: None,
                create_missing: *create,
            }),
            Op::EditFk(t, c, k) => Box::new(EditForeignKey {
                table: table(*t),
                id: cid(*c),
                on_delete: Some(match k {
                    0 => Some("restrict".into()),
                    1 => None,
                    _ => Some("set_null".into()),
                }),
                on_update: (*k == 2).then(|| Some("cascade".into())),
            }),
            Op::AddObject(k, o, g) => {
                let kind = [
                    ObjectKind::View,
                    ObjectKind::Procedure,
                    ObjectKind::Sequence,
                    ObjectKind::Enum,
                    ObjectKind::Trigger,
                ][*k as usize];
                let attrs = match kind {
                    ObjectKind::View => vec![ObjectAttr::DependsOn(vec![table(0)])],
                    ObjectKind::Trigger => vec![ObjectAttr::Table(table(1))],
                    ObjectKind::Sequence => vec![ObjectAttr::Start(Some(5))],
                    _ => vec![],
                };
                Box::new(AddObject {
                    kind,
                    id: Some(object(*o)),
                    group: group(*g),
                    enum_values: if kind == ObjectKind::Enum {
                        vec!["a".into()]
                    } else {
                        vec![]
                    },
                    attrs,
                })
            }
            Op::EditObject(o, k) => Box::new(EditObject {
                id: object(*o),
                attrs: vec![match k {
                    0 => ObjectAttr::Comment(Some("note".into())),
                    1 => ObjectAttr::DisplayName(Some("Shown".into())),
                    2 => ObjectAttr::Definition(Some("select 1".into())),
                    _ => ObjectAttr::Start(Some(9)),
                }],
            }),
            Op::DeleteObject(o, r) => Box::new(DeleteObject {
                id: object(*o),
                remove_references: *r,
            }),
            Op::SetEnumValue(k) => Box::new(SetEnumValue {
                enum_id: "e1".into(),
                key: ["a", "b", "c"][*k as usize].into(),
                value: Some("V".into()),
                display_name: None,
            }),
            Op::DeleteEnumValue(k) => Box::new(DeleteEnumValue {
                enum_id: "e1".into(),
                key: ["a", "b", "c"][*k as usize].into(),
            }),
            Op::MoveObject(o, g) => Box::new(MoveObject {
                id: object(*o),
                to: group(*g),
            }),
            Op::AddGroup(g, p) => Box::new(AddGroup {
                id: GROUP_IDS[*g].into(),
                parent: p.map(|p| GROUP_IDS[p].to_string()),
                display_name: Some("G".into()),
                comment: None,
                color: None,
            }),
            Op::EditGroup(g, k) => Box::new(EditGroup {
                id: GROUP_IDS[*g].into(),
                edits: vec![match k {
                    0 => GroupEdit::Comment(Some("about".into())),
                    1 => GroupEdit::DisplayName(None),
                    _ => GroupEdit::Color(Some("#336699".into())),
                }],
            }),
            Op::DeleteGroup(g, k) => Box::new(DeleteGroup {
                id: GROUP_IDS[*g].into(),
                contents: match k {
                    0 | 1 => GroupContents::MoveToParent,
                    _ => GroupContents::Delete {
                        remove_references: true,
                    },
                },
            }),
            Op::BulkEditFields(ts, k) => Box::new(BulkEditFields {
                targets: ts.iter().map(|(t, f)| (table(*t), field(*f))).collect(),
                edits: vec![match k {
                    0 => FieldEdit::Nullable(true),
                    1 => FieldEdit::Comment(Some("bulk".into())),
                    _ => FieldEdit::Length(Some(7)),
                }],
            }),
            Op::BulkEditObjects(os) => Box::new(BulkEditObjects {
                ids: os.iter().map(|o| object(*o)).collect(),
                attrs: vec![ObjectAttr::Comment(Some("bulk".into()))],
            }),
            Op::BulkMove(os, g) => Box::new(BulkMoveObjects {
                ids: os.iter().map(|o| object(*o)).collect(),
                to: group(*g),
            }),
            Op::BulkDelete(os, r) => Box::new(BulkDeleteObjects {
                ids: os.iter().map(|o| object(*o)).collect(),
                remove_references: *r,
            }),
        }
    }
}

/// Every Project file, so created and deleted Group files are covered.
fn snapshot(s: &Session) -> BTreeMap<String, Option<String>> {
    s.files()
        .into_iter()
        .map(|n| {
            let text = s.file_text(&n).map(String::from);
            (n, text)
        })
        .collect()
}

fn check_roundtrip(split: bool, ops: &[Op], chunk_bytes: usize) -> Result<(), TestCaseError> {
    let dir = fixture(split);
    let mut s = Session::open_with_chunk_bytes(&dir, chunk_bytes).unwrap();
    let original = snapshot(&s);
    let mut states = vec![original.clone()];
    for o in ops {
        let before = snapshot(&s);
        let result = s.apply(o.command().as_ref());
        let after = snapshot(&s);
        match result {
            Err(_) => prop_assert_eq!(&before, &after, "rejected command changed files"),
            Ok(_) => {
                if before != after {
                    states.push(after);
                    // inverse of this one step restores the previous bytes
                    s.undo().unwrap();
                    prop_assert_eq!(snapshot(&s), before);
                    s.redo().unwrap();
                }
            }
        }
        // no accepted edit leaves a new error behind
        prop_assert!(
            !s.diagnostics().iter().any(|d| d.is_error()),
            "{:?}",
            s.diagnostics()
        );
    }
    let edited = snapshot(&s);
    // walk back through every recorded state, then forward again
    for expected in states.iter().rev().skip(1) {
        prop_assert!(s.undo().unwrap());
        prop_assert_eq!(&snapshot(&s), expected);
    }
    prop_assert!(!s.undo().unwrap());
    prop_assert_eq!(&snapshot(&s), &original);
    while s.redo().unwrap() {}
    prop_assert_eq!(&snapshot(&s), &edited);

    // the edited text is a valid Project on disk; undoing and saving
    // restores the original files exactly (and removes created ones)
    s.save().unwrap();
    let reopened = kpdb_core::open(&dir);
    prop_assert!(!reopened.has_errors(), "{:?}", reopened.diagnostics);
    while s.undo().unwrap() {}
    s.save().unwrap();
    for (name, text) in &original {
        let on_disk = fs::read_to_string(dir.join(name)).ok();
        prop_assert_eq!(&on_disk, text);
    }
    for f in [
        "g1",
        "g2",
        "sales/g1",
        "sales/g2",
        "billing/g1",
        "billing/g2",
    ] {
        if !original.contains_key(&format!("{f}/group.toml")) {
            prop_assert!(!dir.join(f).exists(), "{f} left behind");
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn apply_then_inverse_restores_every_file_byte_for_byte(
        split in any::<bool>(),
        ops in proptest::collection::vec(op(), 1..14),
    ) {
        check_roundtrip(split, &ops, 32 * 1024)?;
    }

    /// The same, with every Object in a chunk of its own.
    #[test]
    fn chunked_apply_then_inverse_restores_every_file_byte_for_byte(
        split in any::<bool>(),
        ops in proptest::collection::vec(op(), 1..14),
    ) {
        check_roundtrip(split, &ops, 1)?;
    }
}

/// The Session's Project and Diagnostics equal what opening its files from
/// scratch gives: the incremental update and the full read agree exactly,
/// Diagnostic locations and order included.
fn matches_fresh_open(s: &mut Session, dir: &std::path::Path) -> Result<(), TestCaseError> {
    s.save().unwrap();
    let fresh = kpdb_core::open(dir);
    prop_assert_eq!(s.diagnostics(), &fresh.diagnostics[..]);
    let fresh = fresh.project.unwrap();
    prop_assert_eq!(
        format!("{:?}", s.project().manifest),
        format!("{:?}", fresh.manifest)
    );
    Ok(())
}

/// Two Sessions hold the same Project and report the same Diagnostics (up to
/// where in a file they point). The text may differ in where toml_edit puts
/// a table that had no header of its own before an edit.
fn same_project(a: &Session, b: &Session) -> Result<(), TestCaseError> {
    prop_assert_eq!(
        format!("{:?}", a.project().manifest),
        format!("{:?}", b.project().manifest)
    );
    let plain = |s: &Session| -> Vec<(String, String, Option<String>)> {
        s.diagnostics()
            .iter()
            .map(|d| (d.code.to_string(), d.message.clone(), d.id_path.clone()))
            .collect()
    };
    prop_assert_eq!(plain(a), plain(b));
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Editing in tiny chunks gives the Project, accept/reject decisions and
    /// Diagnostics of editing each file whole, undo and redo walk the same
    /// states, and after every step the incremental update equals a full
    /// read of the files (Diagnostic locations and order included).
    #[test]
    fn chunked_editing_matches_whole_file_editing(
        split in any::<bool>(),
        ops in proptest::collection::vec(op(), 1..12),
    ) {
        let dir = fixture(split);
        let mut whole = Session::open_with_chunk_bytes(&dir, usize::MAX / 4).unwrap();
        let mut chunked = Session::open_with_chunk_bytes(&dir, 1).unwrap();
        same_project(&whole, &chunked)?;
        for o in &ops {
            let a = whole.apply(o.command().as_ref());
            let b = chunked.apply(o.command().as_ref());
            prop_assert_eq!(a.is_ok(), b.is_ok());
            if let (Ok(a), Ok(b)) = (&a, &b) {
                prop_assert_eq!(&a.changed_ids, &b.changed_ids);
                prop_assert_eq!(&a.files, &b.files);
            }
            same_project(&whole, &chunked)?;
            matches_fresh_open(&mut chunked, &dir)?;
        }
        while whole.undo().unwrap() {
            prop_assert!(chunked.undo().unwrap());
            same_project(&whole, &chunked)?;
            matches_fresh_open(&mut chunked, &dir)?;
        }
        prop_assert!(!chunked.undo().unwrap());
        while whole.redo().unwrap() {
            prop_assert!(chunked.redo().unwrap());
            matches_fresh_open(&mut chunked, &dir)?;
        }
        same_project(&whole, &chunked)?;
    }
}
