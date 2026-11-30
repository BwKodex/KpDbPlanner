//! A Project written with Windows line endings keeps them: editing and
//! saving changes only the lines that were edited, never the others.

use std::fs;
use std::path::{Path, PathBuf};

use kpdb_core::command::{AddField, AddGroup, AddTable, EditTable, MoveNode, Session, TableEdit};
use kpdb_core::convert::{convert, Storage};

const LF: &str = "format_version = 1\nname = \"shop\" # the shop\n\n[groups.sales]\ndisplay_name = \"Sales\"\n\n# Customers of the shop.\n[tables.customer]\ngroup = \"sales\"\ndisplay_name = \"Customer\"\nprimary_key = [\"id\"]\n\n[tables.customer.fields.id]\ntype = \"integer\" # surrogate key\nidentity = true\n";

fn crlf(s: &str) -> String {
    s.replace('\n', "\r\n")
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kpdb-eol-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn read(d: &Path, rel: &str) -> String {
    fs::read_to_string(d.join(rel)).unwrap()
}

/// (CRLF line breaks, bare LF line breaks) in `text`.
fn breaks(text: &str) -> (usize, usize) {
    let crlf = text.matches("\r\n").count();
    (crlf, text.matches('\n').count() - crlf)
}

fn add_invoice(s: &mut Session) {
    s.apply(&AddTable {
        id: Some("invoice".into()),
        group: Some("sales".into()),
        db_name: Some("Invoice".into()),
        display_name: None,
    })
    .unwrap();
    s.apply(&AddField {
        table: "invoice".into(),
        id: "id".into(),
        ty: "integer".into(),
        edits: vec![],
    })
    .unwrap();
}

#[test]
fn opening_a_crlf_project_is_not_a_change_on_disk_or_a_dirty_session() {
    let d = dir("open");
    fs::write(d.join("kpdb.toml"), crlf(LF)).unwrap();
    let s = Session::open(&d).unwrap();
    assert!(!s.is_dirty());
    assert!(s.changed_on_disk().is_empty());
    assert_eq!(
        s.file_text("kpdb.toml").unwrap(),
        LF,
        "the working copy is LF"
    );
}

#[test]
fn editing_a_crlf_file_keeps_every_line_ending_and_every_untouched_line() {
    let d = dir("edit");
    fs::write(d.join("kpdb.toml"), crlf(LF)).unwrap();
    let mut s = Session::open(&d).unwrap();
    add_invoice(&mut s);
    s.apply(&EditTable {
        id: "customer".into(),
        edits: vec![TableEdit::Comment(Some("Who buys.".into()))],
    })
    .unwrap();
    s.save().unwrap();
    let on_disk = read(&d, "kpdb.toml");
    let (crlf_n, lf_n) = breaks(&on_disk);
    assert_eq!(lf_n, 0, "no bare LF in a CRLF file: {on_disk:?}");
    assert!(crlf_n > 15);
    for line in crlf(LF).split_inclusive("\r\n") {
        assert!(on_disk.contains(line), "untouched line lost: {line:?}");
    }
    // and what was added is there, in the same style
    assert!(on_disk.contains("[tables.invoice]\r\n"));
    // a Session on the saved file sees exactly the same working copy as ours
    assert_eq!(
        Session::open(&d).unwrap().file_text("kpdb.toml"),
        s.file_text("kpdb.toml")
    );
}

#[test]
fn an_lf_project_stays_lf() {
    let d = dir("lf");
    fs::write(d.join("kpdb.toml"), LF).unwrap();
    let mut s = Session::open(&d).unwrap();
    add_invoice(&mut s);
    s.save().unwrap();
    let (crlf_n, lf_n) = breaks(&read(&d, "kpdb.toml"));
    assert_eq!(crlf_n, 0);
    assert!(lf_n > 15);
}

#[test]
fn a_mixed_file_is_written_in_the_style_most_of_its_lines_use() {
    let d = dir("mixed");
    let mixed = format!("{}\nname_extra = 1\n", crlf(LF)); // CRLF almost everywhere, one LF at the end
    fs::write(d.join("kpdb.toml"), mixed).unwrap();
    let mut s = Session::open(&d).unwrap();
    add_invoice(&mut s);
    s.save().unwrap();
    assert_eq!(breaks(&read(&d, "kpdb.toml")).1, 0);
}

#[test]
fn a_changed_on_disk_check_ignores_only_the_line_ending_style_nothing_else() {
    let d = dir("changed");
    fs::write(d.join("kpdb.toml"), crlf(LF)).unwrap();
    let s = Session::open(&d).unwrap();
    fs::write(d.join("kpdb.toml"), crlf(&LF.replace("shop", "store"))).unwrap();
    assert_eq!(s.changed_on_disk(), vec!["kpdb.toml".to_string()]);
}

#[test]
fn new_files_follow_the_manifest_and_each_existing_file_keeps_its_own_style() {
    let d = dir("split");
    fs::write(d.join("kpdb.toml"), crlf(LF)).unwrap();
    convert(&d, Storage::Split).unwrap();
    // a CRLF project converted to split storage is CRLF throughout
    assert_eq!(breaks(&read(&d, "kpdb.toml")).1, 0);
    assert_eq!(breaks(&read(&d, "sales/group.toml")).1, 0);
    // one file in this split project was authored with LF: it stays LF
    fs::write(
        d.join("sales/group.toml"),
        read(&d, "sales/group.toml").replace("\r\n", "\n"),
    )
    .unwrap();
    let mut s = Session::open(&d).unwrap();
    s.apply(&AddGroup {
        id: "billing".into(),
        parent: None,
        display_name: None,
        comment: None,
        color: None,
    })
    .unwrap();
    s.apply(&AddTable {
        id: Some("t2".into()),
        group: Some("sales".into()),
        db_name: None,
        display_name: None,
    })
    .unwrap();
    s.apply(&MoveNode::new("main", "customer", 40, 40)).unwrap(); // creates layouts/main.toml
    s.save().unwrap();
    assert_eq!(
        breaks(&read(&d, "sales/group.toml")).0,
        0,
        "the LF file stays LF"
    );
    assert_eq!(
        breaks(&read(&d, "billing/group.toml")).1,
        0,
        "a new Group file follows the manifest: CRLF"
    );
    assert_eq!(
        breaks(&read(&d, "layouts/main.toml")).1,
        0,
        "a new Layout file follows the manifest: CRLF"
    );
    assert_eq!(breaks(&read(&d, "kpdb.toml")).1, 0);
}

#[test]
fn converting_a_crlf_project_to_split_and_back_returns_the_original_bytes() {
    let d = dir("roundtrip");
    let original = crlf(LF);
    fs::write(d.join("kpdb.toml"), &original).unwrap();
    convert(&d, Storage::Split).unwrap();
    convert(&d, Storage::Single).unwrap();
    assert_eq!(read(&d, "kpdb.toml"), original);
}

#[test]
fn undo_after_a_save_restores_the_original_crlf_bytes() {
    let d = dir("undo");
    let original = crlf(LF);
    fs::write(d.join("kpdb.toml"), &original).unwrap();
    let mut s = Session::open(&d).unwrap();
    add_invoice(&mut s);
    s.save().unwrap();
    while s.can_undo() {
        s.undo().unwrap();
    }
    s.save().unwrap();
    assert_eq!(read(&d, "kpdb.toml"), original);
}

#[test]
fn migrating_a_crlf_project_keeps_its_line_endings_and_an_up_to_date_crlf_guide_is_not_stale() {
    use kpdb_core::lifecycle::{guide_text, init, InitOptions};
    use kpdb_core::migrate::{migrate, Files, Mode, Step};

    fn rename_name(files: &mut Files) -> Result<(), String> {
        let doc = files.get_mut("kpdb.toml").ok_or("no manifest")?;
        doc["name"] = toml_edit::value("renamed");
        Ok(())
    }
    let step = Step {
        from: 1,
        to: 2,
        description: "rename",
        apply: rename_name,
    };

    let d = dir("migrate");
    init(
        &d,
        &InitOptions {
            name: Some("shop".into()),
            dialects: vec![],
        },
    )
    .unwrap();
    fs::write(d.join("kpdb.toml"), crlf(&read(&d, "kpdb.toml"))).unwrap();
    fs::write(d.join("KPDB_GUIDE.md"), crlf(&guide_text(1))).unwrap();
    let before = read(&d, "kpdb.toml");
    let report = migrate(&d, &[step], Mode::Apply).unwrap();
    assert!(report.written);
    let after = read(&d, "kpdb.toml");
    assert_eq!(breaks(&after).1, 0, "still CRLF: {after:?}");
    assert!(after.contains("name = \"renamed\"\r\n"));
    assert!(after.contains("format_version = 2\r\n"));
    // only the migrated lines differ
    let (b, a): (Vec<_>, Vec<_>) = (
        before.split("\r\n").collect(),
        after.split("\r\n").collect(),
    );
    assert_eq!(b.len(), a.len());
    assert_eq!(b.iter().zip(&a).filter(|(x, y)| x != y).count(), 2);
    // the guide was refreshed (version changed) in its own style
    assert_eq!(breaks(&read(&d, "KPDB_GUIDE.md")).1, 0);
}
