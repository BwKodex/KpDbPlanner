//! `skill install`: save the Agent skill into a repository
//! (seam: kpdb_core::skill::install).

use std::fs;
use std::path::{Path, PathBuf};

use kpdb_core::skill::{install, FileOutcome, InstallOptions, InstallReport};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kpdb-skill-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn project(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("kpdb.toml"), "format_version = 1\n").unwrap();
}

fn opts() -> InstallOptions {
    InstallOptions::default()
}

fn outcomes(r: &InstallReport) -> Vec<FileOutcome> {
    r.files.iter().map(|f| f.outcome).collect()
}

#[test]
fn without_a_git_root_the_skill_is_saved_next_to_the_project() {
    let root = tmp("nogit");
    project(&root);
    let r = install(&root, &opts()).unwrap();
    let dir = root.join(".agents/skills/kpdb-project");
    assert!(dir.join("SKILL.md").is_file());
    assert!(dir.join("reference.md").is_file());
    assert_eq!(outcomes(&r), vec![FileOutcome::Written; 2]);
    assert_eq!(r.skill_dir, dir);
}

#[test]
fn a_project_in_a_subfolder_saves_to_the_git_root() {
    let root = tmp("git");
    fs::create_dir_all(root.join(".git")).unwrap();
    let p = root.join("db/shop");
    project(&p);
    let r = install(&p, &opts()).unwrap();
    assert!(root.join(".agents/skills/kpdb-project/SKILL.md").is_file());
    assert!(!p.join(".agents").exists());
    assert!(
        r.instruction_block.contains("db/shop"),
        "{}",
        r.instruction_block
    );
    assert!(
        r.instruction_block
            .contains(".agents/skills/kpdb-project/SKILL.md"),
        "{}",
        r.instruction_block
    );
}

#[test]
fn a_manifest_path_counts_as_its_project() {
    let root = tmp("manifest");
    project(&root);
    install(&root.join("kpdb.toml"), &opts()).unwrap();
    assert!(root.join(".agents/skills/kpdb-project/SKILL.md").is_file());
}

#[test]
fn a_chosen_destination_holds_the_skill_folder() {
    let root = tmp("dest");
    project(&root);
    let dest = root.join("elsewhere/skills");
    let r = install(
        &root,
        &InstallOptions {
            destination: Some(dest.clone()),
            force: false,
        },
    )
    .unwrap();
    assert!(dest.join("kpdb-project/SKILL.md").is_file());
    assert!(!root.join(".agents").exists());
    assert_eq!(r.skill_dir, dest.join("kpdb-project"));
}

#[test]
fn every_file_carries_a_marker_and_the_skill_keeps_valid_front_matter() {
    let root = tmp("fm");
    project(&root);
    install(&root, &opts()).unwrap();
    let dir = root.join(".agents/skills/kpdb-project");
    let skill = fs::read_to_string(dir.join("SKILL.md")).unwrap();
    assert!(skill.starts_with("---\n"), "front matter comes first");
    let end = skill[4..].find("\n---\n").expect("front matter closes") + 4;
    let fm = &skill[4..end];
    assert!(
        fm.contains("kpdb-agent-skill"),
        "marker inside front matter"
    );
    assert!(fm.lines().any(|l| l.starts_with("name: kpdb-project")));
    assert!(fm.lines().any(|l| l.starts_with("description: ")));
    let reference = fs::read_to_string(dir.join("reference.md")).unwrap();
    assert!(reference.starts_with("<!-- kpdb-agent-skill"));
    for t in [&skill, &reference] {
        assert!(!t.contains("{marker}"));
        assert!(!t.to_lowercase().contains("claude"));
    }
}

#[test]
fn re_running_reports_everything_unchanged() {
    let root = tmp("idem");
    project(&root);
    install(&root, &opts()).unwrap();
    let r = install(&root, &opts()).unwrap();
    assert_eq!(outcomes(&r), vec![FileOutcome::Unchanged; 2]);
}

#[test]
fn an_untouched_older_copy_is_updated() {
    let root = tmp("update");
    project(&root);
    install(&root, &opts()).unwrap();
    let f = root.join(".agents/skills/kpdb-project/reference.md");
    let current = fs::read_to_string(&f).unwrap();
    fs::write(&f, format!("{current}\nold trailing text\n")).unwrap();
    let r = install(&root, &opts()).unwrap();
    assert_eq!(
        outcomes(&r),
        vec![FileOutcome::Unchanged, FileOutcome::Updated]
    );
    assert_eq!(fs::read_to_string(&f).unwrap(), current);
}

#[test]
fn a_file_without_its_marker_is_the_users_and_is_refused() {
    let root = tmp("refuse");
    project(&root);
    install(&root, &opts()).unwrap();
    let dir = root.join(".agents/skills/kpdb-project");
    fs::write(dir.join("SKILL.md"), "my own skill\n").unwrap();
    let r = install(&root, &opts()).unwrap();
    assert_eq!(
        outcomes(&r),
        vec![FileOutcome::Refused, FileOutcome::Unchanged]
    );
    assert_eq!(
        fs::read_to_string(dir.join("SKILL.md")).unwrap(),
        "my own skill\n"
    );
    assert!(r.refused_message().unwrap().contains("marker"));
}

#[test]
fn force_overwrites_an_edited_copy() {
    let root = tmp("force");
    project(&root);
    install(&root, &opts()).unwrap();
    let f = root.join(".agents/skills/kpdb-project/SKILL.md");
    fs::write(&f, "my own skill\n").unwrap();
    let r = install(
        &root,
        &InstallOptions {
            destination: None,
            force: true,
        },
    )
    .unwrap();
    assert_eq!(
        outcomes(&r),
        vec![FileOutcome::Updated, FileOutcome::Unchanged]
    );
    assert!(fs::read_to_string(&f).unwrap().starts_with("---\n"));
}

#[test]
fn an_existing_copy_keeps_its_line_endings() {
    let root = tmp("eol");
    project(&root);
    install(&root, &opts()).unwrap();
    let dir = root.join(".agents/skills/kpdb-project");
    for n in ["SKILL.md", "reference.md"] {
        let t = fs::read_to_string(dir.join(n)).unwrap();
        fs::write(dir.join(n), t.replace('\n', "\r\n")).unwrap();
    }
    let r = install(&root, &opts()).unwrap();
    assert_eq!(outcomes(&r), vec![FileOutcome::Unchanged; 2]);
    let f = dir.join("reference.md");
    fs::write(&f, fs::read_to_string(&f).unwrap() + "extra\r\n").unwrap();
    install(&root, &opts()).unwrap();
    let t = fs::read_to_string(&f).unwrap();
    assert!(t.contains("\r\n") && !t.replace("\r\n", "").contains('\n'));
}

#[test]
fn a_folder_that_is_not_a_project_is_refused_and_nothing_is_created() {
    let root = tmp("notproject");
    let err = install(&root, &opts()).unwrap_err();
    assert_eq!(err.code, "KP0504");
    assert!(!root.join(".agents").exists());
}

#[test]
fn an_unwritable_destination_is_an_error() {
    let root = tmp("unwritable");
    project(&root);
    let blocker = root.join("blocker");
    fs::write(&blocker, "a file, not a folder").unwrap();
    let err = install(
        &root,
        &InstallOptions {
            destination: Some(blocker.join("skills")),
            force: false,
        },
    )
    .unwrap_err();
    assert_eq!(err.code, "KP0505");
}

#[test]
fn a_refused_file_means_nothing_is_written() {
    let root = tmp("all-or-nothing");
    project(&root);
    install(&root, &opts()).unwrap();
    let dir = root.join(".agents/skills/kpdb-project");
    // SKILL.md loses its marker; reference.md is an older untouched copy
    fs::write(dir.join("SKILL.md"), "my own skill\n").unwrap();
    let old_ref = format!("{}\nolder reference\n", kpdb_core::skill::FILE_MARKER);
    fs::write(dir.join("reference.md"), &old_ref).unwrap();
    let r = install(&root, &opts()).unwrap();
    assert_eq!(
        outcomes(&r),
        vec![FileOutcome::Refused, FileOutcome::Skipped]
    );
    assert_eq!(
        fs::read_to_string(dir.join("reference.md")).unwrap(),
        old_ref
    );
    assert_eq!(
        fs::read_to_string(dir.join("SKILL.md")).unwrap(),
        "my own skill\n"
    );
    assert!(r.refused_message().unwrap().contains("nothing was written"));
}

#[test]
fn a_refusal_on_a_fresh_folder_creates_nothing() {
    let root = tmp("refuse-fresh");
    project(&root);
    let dir = root.join(".agents/skills/kpdb-project");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("reference.md"), "mine\n").unwrap();
    let r = install(&root, &opts()).unwrap();
    assert_eq!(
        outcomes(&r),
        vec![FileOutcome::Skipped, FileOutcome::Refused]
    );
    assert!(!dir.join("SKILL.md").exists());
}

#[test]
fn a_byte_order_mark_before_the_marker_still_counts() {
    let root = tmp("bom");
    project(&root);
    install(&root, &opts()).unwrap();
    let path = root.join(".agents/skills/kpdb-project/reference.md");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("\u{feff}{text}")).unwrap();
    let r = install(&root, &opts()).unwrap();
    assert!(r.refused_message().is_none(), "{:?}", outcomes(&r));
    assert_eq!(outcomes(&r)[1], FileOutcome::Updated);
}

#[test]
fn the_instruction_block_quotes_the_project_path() {
    let root = tmp("quote");
    let p = root.join("my project");
    project(&p);
    let r = install(&p, &opts()).unwrap();
    assert!(
        r.instruction_block.contains("kpdb validate -p \""),
        "{}",
        r.instruction_block
    );
}
