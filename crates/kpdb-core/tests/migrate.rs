//! `migrate`: forward-only, atomic, format-preserving upgrades
//! (seam: kpdb_core::migrate with the test step, on real folders).

use std::fs;
use std::path::{Path, PathBuf};

use kpdb_core::migrate::{migrate, test_step, Mode, Step};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kpdb-migrate-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn put(dir: &Path, rel: &str, content: &str) {
    let p = dir.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn get(dir: &Path, rel: &str) -> String {
    fs::read_to_string(dir.join(rel)).unwrap()
}

const SINGLE: &str = "\
# Hand-written notes survive.
format_version = 1  # the version
name = \"shop\"

# The customer table.
[tables.customer]
primary_key = [\"id\"]
display_name = \"Customer\"  # shown on diagrams
comment = \"Who buys.\"

[tables.customer.fields.id]
type = \"integer\"
display_name = \"Id\"
";

#[test]
fn check_reports_pending_changes_without_writing() {
    let dir = tmp("check");
    put(&dir, "kpdb.toml", SINGLE);
    let r = migrate(&dir, &[test_step()], Mode::Check).unwrap();
    assert_eq!((r.from, r.to), (1, 2));
    assert!(!r.written);
    assert_eq!(r.changes.len(), 1);
    assert_eq!(r.changes[0].file, "kpdb.toml");
    assert_eq!(get(&dir, "kpdb.toml"), SINGLE);
}

#[test]
fn apply_rewrites_in_place_keeping_comments_and_order() {
    let dir = tmp("apply");
    put(&dir, "kpdb.toml", SINGLE);
    let r = migrate(&dir, &[test_step()], Mode::Apply).unwrap();
    assert!(r.written);
    let expected = SINGLE
        .replace(
            "format_version = 1  # the version",
            "format_version = 2  # the version",
        )
        .replace("display_name", "label");
    assert_eq!(get(&dir, "kpdb.toml"), expected);
}

#[test]
fn apply_covers_every_file_of_a_split_project() {
    let dir = tmp("split");
    put(&dir, "kpdb.toml", "format_version = 1\nname = \"x\"\n");
    put(
        &dir,
        "sales/group.toml",
        "# sales\ndisplay_name = \"Sales\"\n\n[tables.order]\ndisplay_name = \"Order\"\n",
    );
    put(
        &dir,
        "sales/billing/group.toml",
        "display_name = \"Billing\"\n",
    );
    let r = migrate(&dir, &[test_step()], Mode::Apply).unwrap();
    let files: Vec<_> = r.changes.iter().map(|c| c.file.as_str()).collect();
    assert_eq!(
        files,
        vec!["kpdb.toml", "sales/billing/group.toml", "sales/group.toml"]
    );
    assert_eq!(get(&dir, "kpdb.toml"), "format_version = 2\nname = \"x\"\n");
    assert_eq!(
        get(&dir, "sales/group.toml"),
        "# sales\nlabel = \"Sales\"\n\n[tables.order]\nlabel = \"Order\"\n"
    );
    assert_eq!(
        get(&dir, "sales/billing/group.toml"),
        "label = \"Billing\"\n"
    );
}

#[test]
fn a_failing_step_changes_no_file() {
    fn fail_on_billing(files: &mut kpdb_core::migrate::Files) -> Result<(), String> {
        for (name, doc) in files.iter_mut() {
            doc.insert("touched", toml_edit::value(true));
            if name == "sales/group.toml" {
                return Err("cannot migrate sales".into());
            }
        }
        Ok(())
    }
    let dir = tmp("atomic");
    put(&dir, "kpdb.toml", "format_version = 1\n");
    put(&dir, "sales/group.toml", "display_name = \"Sales\"\n");
    let step = Step {
        from: 1,
        to: 2,
        description: "fails halfway",
        apply: fail_on_billing,
    };
    let err = migrate(&dir, &[step], Mode::Apply).unwrap_err();
    assert_eq!(err[0].code, "KP0502");
    assert!(err[0].message.contains("cannot migrate sales"));
    assert_eq!(get(&dir, "kpdb.toml"), "format_version = 1\n");
    assert_eq!(get(&dir, "sales/group.toml"), "display_name = \"Sales\"\n");
}

#[test]
fn newer_format_version_is_refused_with_kp0003() {
    let dir = tmp("newer");
    put(&dir, "kpdb.toml", "format_version = 9\n");
    let err = migrate(&dir, &[test_step()], Mode::Apply).unwrap_err();
    assert_eq!(err[0].code, "KP0003");
    assert!(err[0].message.contains("newer"));
    assert_eq!(get(&dir, "kpdb.toml"), "format_version = 9\n");
}

#[test]
fn project_at_the_latest_version_has_nothing_to_do() {
    let dir = tmp("current");
    put(&dir, "kpdb.toml", "format_version = 1\n");
    let r = migrate(&dir, &[], Mode::Apply).unwrap();
    assert_eq!((r.from, r.to), (1, 1));
    assert!(r.changes.is_empty());
    assert!(!r.written);
}

#[test]
fn steps_chain_forward_in_order() {
    fn add(key: &'static str) -> fn(&mut kpdb_core::migrate::Files) -> Result<(), String> {
        match key {
            "a" => |f| {
                f.get_mut("kpdb.toml")
                    .unwrap()
                    .insert("a", toml_edit::value(1));
                Ok(())
            },
            _ => |f| {
                f.get_mut("kpdb.toml")
                    .unwrap()
                    .insert("b", toml_edit::value(2));
                Ok(())
            },
        }
    }
    let dir = tmp("chain");
    put(&dir, "kpdb.toml", "format_version = 1\n");
    let steps = [
        Step {
            from: 2,
            to: 3,
            description: "b",
            apply: add("b"),
        },
        Step {
            from: 1,
            to: 2,
            description: "a",
            apply: add("a"),
        },
    ];
    let r = migrate(&dir, &steps, Mode::Apply).unwrap();
    assert_eq!((r.from, r.to), (1, 3));
    assert_eq!(r.steps, vec!["a", "b"]);
    assert_eq!(get(&dir, "kpdb.toml"), "format_version = 3\na = 1\nb = 2\n");
}

#[test]
fn a_gap_in_the_chain_is_reported_not_skipped() {
    let dir = tmp("gap");
    put(&dir, "kpdb.toml", "format_version = 1\n");
    let step = Step {
        from: 2,
        to: 3,
        description: "late",
        apply: |_| Ok(()),
    };
    // Only 2 -> 3 exists, so nothing leads away from version 1.
    let r = migrate(&dir, &[step], Mode::Apply);
    assert_eq!(r.unwrap_err()[0].code, "KP0501");
}

#[test]
fn migrate_refreshes_the_agent_guide_that_kpdb_wrote() {
    let dir = tmp("guide-refresh");
    put(&dir, "kpdb.toml", SINGLE);
    let init_guide = kpdb_core::lifecycle::guide_text(1);
    assert!(init_guide.starts_with(kpdb_core::lifecycle::GUIDE_MARKER));
    put(&dir, "KPDB_GUIDE.md", &init_guide);

    let r = migrate(&dir, &[test_step()], Mode::Check).unwrap();
    assert!(r.changes.iter().any(|c| c.file == "KPDB_GUIDE.md"));
    assert_eq!(
        get(&dir, "KPDB_GUIDE.md"),
        init_guide,
        "check writes nothing"
    );

    migrate(&dir, &[test_step()], Mode::Apply).unwrap();
    let guide = get(&dir, "KPDB_GUIDE.md");
    assert!(guide.contains("`format_version = 2`"), "{guide}");
    assert_eq!(guide, kpdb_core::lifecycle::guide_text(2));
}

#[test]
fn migrate_never_touches_a_guide_without_the_marker() {
    let dir = tmp("guide-own");
    put(&dir, "kpdb.toml", SINGLE);
    put(
        &dir,
        "KPDB_GUIDE.md",
        "# My own notes\nformat_version = 1\n",
    );
    let r = migrate(&dir, &[test_step()], Mode::Apply).unwrap();
    assert!(r.changes.iter().all(|c| c.file != "KPDB_GUIDE.md"));
    assert_eq!(
        get(&dir, "KPDB_GUIDE.md"),
        "# My own notes\nformat_version = 1\n"
    );
}

#[test]
fn migrate_does_not_create_a_guide() {
    let dir = tmp("guide-none");
    put(&dir, "kpdb.toml", SINGLE);
    migrate(&dir, &[test_step()], Mode::Apply).unwrap();
    assert!(!dir.join("KPDB_GUIDE.md").exists());
}

#[test]
fn an_up_to_date_guide_alone_is_refreshed_without_a_format_change() {
    let dir = tmp("guide-stale");
    put(&dir, "kpdb.toml", SINGLE);
    let stale = format!("{}\nold text\n", kpdb_core::lifecycle::GUIDE_MARKER);
    put(&dir, "KPDB_GUIDE.md", &stale);
    let r = migrate(&dir, &[], Mode::Apply).unwrap();
    assert!(r.written);
    assert_eq!(
        get(&dir, "KPDB_GUIDE.md"),
        kpdb_core::lifecycle::guide_text(1)
    );
    assert_eq!(get(&dir, "kpdb.toml"), SINGLE);
}

#[test]
fn the_guide_covers_the_whole_workflow() {
    let guide = kpdb_core::lifecycle::guide_text(1);
    for needle in [
        "kpdb export ef",
        "kpdb export django",
        "kpdb export jsonschema",
        "kpdb import",
        "kpdb sync",
        "kpdb layout arrange",
        "--json",
        "Exit codes",
        "`layouts/`",
        "[entries.",
        "format_version = 1",
    ] {
        assert!(guide.contains(needle), "guide lacks {needle}");
    }
}
