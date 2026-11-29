//! The synthetic Project generator, and the incremental core checked on it:
//! after every command, undo and redo, the incrementally updated Project,
//! Diagnostics and impact lists equal what a full read of the files and a
//! scan of the Project give.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_bench::{generate, group_id, subgroup_id, table_id, Shape};
use kpdb_core::command::{
    AddField, AddForeignKey, AddGroup, AddTable, BulkMoveObjects, Command, DeleteField,
    DeleteGroup, DeleteObject, EditField, EditGroup, EditTable, FieldEdit, GroupContents,
    GroupEdit, MoveObject, Reference, ReferenceKind, Session, TableEdit,
};

static N: AtomicU32 = AtomicU32::new(0);

fn temp(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-synth-{label}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn read_all(dir: &std::path::Path) -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, base: &str, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap()).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = format!("{base}{}", e.file_name().to_string_lossy());
            if e.path().is_dir() {
                walk(&e.path(), &format!("{name}/"), out);
            } else {
                out.push((name, fs::read_to_string(e.path()).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out
}

#[test]
fn generation_is_deterministic() {
    for split in [false, true] {
        let (a, b) = (temp("det-a"), temp("det-b"));
        generate(&Shape::small(split), &a).unwrap();
        generate(&Shape::small(split), &b).unwrap();
        assert_eq!(read_all(&a), read_all(&b));
    }
}

#[test]
fn the_full_shape_has_5000_tables_and_50000_fields() {
    let dir = temp("full");
    generate(&Shape::full(false), &dir).unwrap();
    let text = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    let headers = |needle: &str| text.lines().filter(|l| l.contains(needle)).count();
    assert_eq!(
        text.lines()
            .filter(|l| l.starts_with("[tables.") && l.matches('.').count() == 1)
            .count(),
        5_000
    );
    assert_eq!(headers(".fields."), 50_000);
}

#[test]
fn both_forms_of_the_small_shape_validate_cleanly_and_agree() {
    let mut counts = Vec::new();
    for split in [false, true] {
        let dir = temp("small");
        generate(&Shape::small(split), &dir).unwrap();
        let opened = kpdb_core::open(&dir);
        assert!(opened.diagnostics.is_empty(), "{:?}", opened.diagnostics);
        let m = opened.project.unwrap().manifest;
        counts.push((m.tables.len(), m.views.len(), m.groups.len()));
        let fields: usize = m.tables.values().map(|t| t.fields.len()).sum();
        assert_eq!(fields, 60 * 6);
    }
    assert_eq!(counts[0], counts[1]);
}

/// Every Object, with what refers to it, by scanning the Project: the
/// oracle for the index-based `Session::impact`.
fn scan_impact(s: &Session, id: &str) -> Vec<(ReferenceKind, String, String)> {
    let m = &s.project().manifest;
    let mut out = Vec::new();
    for (tid, t) in &m.tables {
        for (fk_id, fk) in &t.foreign_keys {
            if fk.references == id {
                out.push((
                    ReferenceKind::ForeignKey,
                    format!("{tid}.{fk_id}"),
                    tid.clone(),
                ));
            }
        }
    }
    for (vid, v) in &m.views {
        if v.depends_on.iter().any(|d| d == id) {
            out.push((ReferenceKind::ViewDependency, vid.clone(), vid.clone()));
        }
    }
    for (tid, t) in &m.triggers {
        if t.table == id {
            out.push((ReferenceKind::Trigger, tid.clone(), tid.clone()));
        }
    }
    for (tid, t) in &m.tables {
        for (fid, f) in &t.fields {
            if f.enum_ref.as_deref() == Some(id) {
                out.push((
                    ReferenceKind::EnumField,
                    format!("{tid}.{fid}"),
                    tid.clone(),
                ));
            }
        }
    }
    for (tid, t) in &m.tables {
        for (fid, f) in &t.fields {
            if f.default.as_ref().and_then(|d| d.sequence.as_deref()) == Some(id) {
                out.push((
                    ReferenceKind::SequenceDefault,
                    format!("{tid}.{fid}"),
                    tid.clone(),
                ));
            }
        }
    }
    out
}

fn impact_matches_scan(s: &Session) {
    let m = &s.project().manifest;
    let ids: Vec<String> = m
        .objects()
        .into_iter()
        .map(|(i, _)| i.to_string())
        .collect();
    for id in ids {
        let got: Vec<(ReferenceKind, String, String)> = s
            .impact(&id)
            .into_iter()
            .filter(|r: &Reference| r.kind != ReferenceKind::Layout)
            .map(|r| (r.kind, r.from, r.owner))
            .collect();
        assert_eq!(got, scan_impact(s, &id), "impact of `{id}`");
    }
}

fn matches_fresh_open(s: &mut Session, dir: &std::path::Path) {
    s.save().unwrap();
    let fresh = kpdb_core::open(dir);
    assert_eq!(s.diagnostics(), &fresh.diagnostics[..]);
    assert_eq!(
        format!("{:?}", s.project().manifest),
        format!("{:?}", fresh.project.unwrap().manifest)
    );
    impact_matches_scan(s);
}

fn script(shape: &Shape) -> Vec<Box<dyn Command>> {
    let last = shape.tables - 1;
    vec![
        Box::new(EditField {
            table: table_id(7),
            id: "f1".into(),
            edits: vec![FieldEdit::Comment(Some("changed".into()))],
        }),
        Box::new(AddField {
            table: table_id(7),
            id: "extra".into(),
            ty: "string".into(),
            edits: vec![FieldEdit::Length(Some(20))],
        }),
        Box::new(AddTable {
            id: Some("brand_new".into()),
            group: Some(subgroup_id(1, 1)),
            db_name: Some("BrandNew".into()),
            display_name: None,
        }),
        Box::new(AddForeignKey {
            table: "brand_new".into(),
            id: "fk_new".into(),
            fields: vec!["parent_id".into()],
            references: table_id(last),
            references_fields: vec![],
            on_delete: None,
            on_update: None,
            db_name: None,
            create_missing: true,
        }),
        Box::new(EditTable {
            id: table_id(30),
            edits: vec![TableEdit::DisplayName(Some("Renamed".into()))],
        }),
        Box::new(MoveObject {
            id: table_id(11),
            to: Some(subgroup_id(2, 3)),
        }),
        Box::new(BulkMoveObjects {
            ids: vec![table_id(3), table_id(33), table_id(43)],
            to: Some(group_id(1)),
        }),
        Box::new(EditGroup {
            id: subgroup_id(0, 2),
            edits: vec![GroupEdit::Color(Some("blue".into()))],
        }),
        Box::new(AddGroup {
            id: "fresh".into(),
            parent: Some(group_id(2)),
            display_name: Some("Fresh".into()),
            comment: None,
            color: None,
        }),
        // a Table referenced by a foreign key, with references removed too
        Box::new(DeleteObject {
            id: table_id(last - 1),
            remove_references: true,
        }),
        Box::new(DeleteField {
            table: table_id(8),
            id: "f0".into(),
        }),
        Box::new(DeleteGroup {
            id: subgroup_id(1, 0),
            contents: GroupContents::MoveToParent,
        }),
    ]
}

fn differential(split: bool, chunk_bytes: usize) {
    let dir = temp("diff");
    let shape = Shape::small(split);
    generate(&shape, &dir).unwrap();
    let mut s = Session::open_with_chunk_bytes(&dir, chunk_bytes).unwrap();
    assert!(s.diagnostics().is_empty());
    impact_matches_scan(&s);
    let mut applied = 0;
    for cmd in script(&shape) {
        // some steps may be refused (a deleted Table's neighbours): the
        // Session must then be unchanged
        let before = format!("{:?}", s.project().manifest);
        match s.apply(cmd.as_ref()) {
            Ok(_) => applied += 1,
            Err(_) => assert_eq!(before, format!("{:?}", s.project().manifest)),
        }
        matches_fresh_open(&mut s, &dir);
    }
    assert!(applied >= 10, "only {applied} commands were accepted");
    while s.undo().unwrap() {
        matches_fresh_open(&mut s, &dir);
    }
    while s.redo().unwrap() {
        matches_fresh_open(&mut s, &dir);
    }
}

#[test]
fn incremental_updates_equal_full_reads_single_file() {
    differential(false, 512);
    differential(false, 64 * 1024);
}

#[test]
fn incremental_updates_equal_full_reads_split() {
    differential(true, 512);
    differential(true, 64 * 1024);
}
