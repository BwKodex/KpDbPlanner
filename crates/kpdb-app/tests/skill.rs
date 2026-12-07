//! "Save agent skill to Project...": the app command saves the Agent skill to
//! the chosen folder (or the default one) and returns the instruction block.

use kpdb_app::AppCore;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kpdb-appskill-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn the_command_saves_to_the_chosen_folder_and_returns_the_instruction_block() {
    let dir = scratch("chosen");
    let app = AppCore::new();
    app.new_project(&dir, None).unwrap();
    let chosen = dir.join("my-skills");
    let saved = app.save_skill(Some(&chosen)).unwrap();
    assert!(chosen.join("kpdb-project/SKILL.md").is_file());
    assert!(chosen.join("kpdb-project/reference.md").is_file());
    assert_eq!(saved.files.len(), 2);
    assert!(saved.files.iter().all(|f| f.outcome == "written"));
    assert!(saved.instruction_block.contains("KPDB_GUIDE.md"));
}

#[test]
fn the_picker_starts_at_the_default_destination_which_is_used_when_nothing_is_chosen() {
    let dir = scratch("default");
    let app = AppCore::new();
    app.new_project(&dir, None).unwrap();
    let default = app.skill_default_destination().unwrap();
    assert!(default.ends_with(".agents/skills"), "{default}");
    app.save_skill(None).unwrap();
    assert!(std::path::Path::new(&default)
        .join("kpdb-project/SKILL.md")
        .is_file());
}

#[test]
fn an_edited_copy_is_refused_with_the_message_the_cli_gives() {
    let dir = scratch("refused");
    let app = AppCore::new();
    app.new_project(&dir, None).unwrap();
    app.save_skill(None).unwrap();
    std::fs::write(dir.join(".agents/skills/kpdb-project/SKILL.md"), "mine\n").unwrap();
    let err = app.save_skill(None).unwrap_err();
    assert!(err.diagnostics[0].message.contains("marker"));
}

#[test]
fn without_an_open_project_it_is_an_error() {
    assert!(AppCore::new().save_skill(None).is_err());
}
