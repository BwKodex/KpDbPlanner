//! A Group's own keys stay at the top of its `group.toml`, even when its
//! `[groups.x]` table comes after the Objects in the manifest (a Group added
//! later). They once rendered after the tables, inside the last of them.

use std::fs;

use kpdb_core::convert::{convert, Storage};

const LATE_GROUP: &str = "format_version = 1\n\n[tables.a]\ngroup = \"g\"\nprimary_key = [\"id\"]\n\n[tables.a.fields.id]\ntype = \"integer\"\n\n[tables.a.foreign_keys.fk_x]\nfields = [\"id\"]\nreferences = \"a\"\n\n[groups.g]\ndisplay_name = \"Late group\"\ncolor = \"#ef4444\"\n";

#[test]
fn a_group_declared_after_its_tables_keeps_its_keys_at_the_top_of_its_file() {
    let d = std::env::temp_dir().join(format!("kpdb-late-group-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("kpdb.toml"), LATE_GROUP).unwrap();
    convert(&d, Storage::Split).unwrap();
    let split = fs::read_to_string(d.join("g/group.toml")).unwrap();
    assert!(
        split.starts_with("display_name = \"Late group\"\ncolor = \"#ef4444\"\n"),
        "{split}"
    );
    assert_eq!(split.matches("display_name").count(), 1);
    // the Project still reads, with the Group's name and colour on the Group
    let project = kpdb_core::project::open(&d.join("kpdb.toml"))
        .project
        .unwrap();
    let g = &project.manifest.groups["g"];
    assert_eq!(g.display_name.as_deref(), Some("Late group"));
    assert_eq!(g.color.as_deref(), Some("#ef4444"));
    convert(&d, Storage::Single).unwrap();
    let single = fs::read_to_string(d.join("kpdb.toml")).unwrap();
    assert!(
        single.contains("[groups.g]\ndisplay_name = \"Late group\"\ncolor = \"#ef4444\"\n"),
        "{single}"
    );
}
