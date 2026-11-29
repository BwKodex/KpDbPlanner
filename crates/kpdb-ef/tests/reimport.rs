//! Re-importing an EF Source: the merge sees code changes, and never alters
//! what the code now uses constructs of that this import cannot map.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::Session;
use kpdb_core::plan::Change;
use kpdb_ef::plan_source;

static N: AtomicU32 = AtomicU32::new(0);

fn project(model: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-ef-re-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("kpdb.toml"),
        "format_version = 1\n\n[sources.ef]\nkind = \"ef\"\ndialect = \"postgresql\"\npath = \"src\"\n",
    )
    .unwrap();
    fs::write(dir.join("src/Model.cs"), model).unwrap();
    dir
}

fn import_and_save(dir: &Path) {
    let mut s = Session::open(dir).unwrap();
    let plan = plan_source(&s, "ef").unwrap();
    plan.apply(&mut s).unwrap();
    s.save().unwrap();
}

const V1: &str = r#"
public class Dog { public int Id { get; set; } public string Name { get; set; } }
public class Ctx : DbContext { public DbSet<Dog> Dogs { get; set; } }
"#;

#[test]
fn a_code_change_becomes_an_update_in_the_plan() {
    let dir = project(V1);
    import_and_save(&dir);
    fs::write(
        dir.join("src/Model.cs"),
        V1.replace(
            "public string Name",
            "public int Age { get; set; } public string Name",
        ),
    )
    .unwrap();
    let s = Session::open(&dir).unwrap();
    let plan = plan_source(&s, "ef").unwrap();
    assert!(
        plan.changes
            .iter()
            .any(|c| matches!(c, Change::UpdateObject { id, .. } if id == "dogs")),
        "{:?}",
        plan.changes
    );
}

#[test]
fn an_entity_that_becomes_unmapped_is_kept_not_removed() {
    let dir = project(V1);
    import_and_save(&dir);
    // Dog now derives from an entity: inheritance is unmapped.
    fs::write(
        dir.join("src/Model.cs"),
        r#"
public class Animal { public int Id { get; set; } }
public class Dog : Animal { public string Name { get; set; } }
public class Ctx : DbContext {
    public DbSet<Animal> Animals { get; set; }
    public DbSet<Dog> Dogs { get; set; }
}
"#,
    )
    .unwrap();
    let s = Session::open(&dir).unwrap();
    let plan = plan_source(&s, "ef").unwrap();
    assert!(
        !plan
            .changes
            .iter()
            .any(|c| matches!(c, Change::RemoveObject { .. } | Change::UpdateObject { .. })),
        "{:?}",
        plan.changes
    );
    let codes: Vec<_> = plan.diagnostics.iter().map(|d| d.code).collect();
    assert!(codes.contains(&"KP1416"), "{codes:?}");
    assert!(plan.baseline.objects.contains_key("dogs"));
}
