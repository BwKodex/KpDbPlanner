//! What `kpdb export ef` writes imports back to the Project it came from:
//! the `kpdb:` markers keep every Object, Field and foreign key Id.
//! Uses the export's golden outputs of the CLI tests as the C# input.
use std::fs;
use std::path::{Path, PathBuf};

use kpdb_core::command::Session;
use kpdb_ef::plan_source;

fn golden() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../kpdb-cli/tests/golden")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        let target = to.join(p.file_name().unwrap());
        if p.is_dir() {
            copy_dir(&p, &target);
        } else {
            fs::copy(&p, &target).unwrap();
        }
    }
}

/// (table id, field ids, primary key, [(fk id, fields, references, references_fields)])
type Shape = Vec<(
    String,
    Vec<String>,
    Vec<String>,
    Vec<(String, Vec<String>, String, Vec<String>)>,
)>;

fn shape(s: &Session) -> Shape {
    let mut out: Shape = s
        .project()
        .manifest
        .tables
        .iter()
        .map(|(id, t)| {
            (
                id.clone(),
                t.fields.keys().cloned().collect(),
                t.primary_key.clone(),
                t.foreign_keys
                    .iter()
                    .map(|(fid, f)| {
                        (
                            fid.clone(),
                            f.fields.clone(),
                            f.references.clone(),
                            f.references_fields.clone(),
                        )
                    })
                    .collect(),
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn exported_code_imports_back_to_the_same_ids() {
    let mut checked = 0;
    for entry in fs::read_dir(golden()).unwrap() {
        let case = entry.unwrap().path();
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        if !name.starts_with("export-ef-") || !case.join("expected/ef").is_dir() {
            continue;
        }
        let original = Session::open(&case.join("project")).unwrap();
        if original.project().manifest.tables.is_empty() {
            continue;
        }
        let dir = std::env::temp_dir().join(format!("kpdb-ef-rt-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("kpdb.toml"),
            "format_version = 1\n\n[sources.ef]\nkind = \"ef\"\ndialect = \"postgresql\"\npath = \"ef\"\n",
        )
        .unwrap();
        copy_dir(&case.join("expected/ef"), &dir.join("ef"));
        let mut s = Session::open(&dir).unwrap();
        let plan = plan_source(&s, "ef").unwrap();
        plan.apply(&mut s).unwrap();
        assert_eq!(shape(&s), shape(&original), "case {name}");
        checked += 1;
    }
    assert!(checked >= 5, "only {checked} export cases found");
}

#[test]
fn ids_survive_when_db_names_differ() {
    let original = r#"format_version = 1
name = "shop"

[tables.customer]
db_name = "TBL_CUST"
primary_key = ["cust_no"]

[tables.customer.fields.cust_no]
db_name = "CUST_NO"
type = "integer"

[tables.invoice]
db_name = "TBL_INV"
primary_key = ["inv_no"]

[tables.invoice.fields.inv_no]
db_name = "INV_NO"
type = "integer"

[tables.invoice.fields.owner]
db_name = "OWNER_REF"
type = "integer"

[tables.invoice.foreign_keys.fk_owner]
fields = ["owner"]
references = "customer"
db_name = "FK_INV_OWNER"
"#;
    let dir = std::env::temp_dir().join(format!("kpdb-ef-rt-names-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("kpdb.toml"), original).unwrap();
    let source = Session::open(&dir).unwrap();
    let out = kpdb_core::export::ef::generate(source.project());
    let target = std::env::temp_dir().join(format!("kpdb-ef-rt-names2-{}", std::process::id()));
    let _ = fs::remove_dir_all(&target);
    fs::create_dir_all(target.join("ef")).unwrap();
    for f in &out.files {
        fs::write(target.join("ef").join(&f.path), &f.content).unwrap();
    }
    fs::write(
        target.join("kpdb.toml"),
        "format_version = 1\n\n[sources.ef]\nkind = \"ef\"\ndialect = \"postgresql\"\npath = \"ef\"\n",
    )
    .unwrap();
    let mut s = Session::open(&target).unwrap();
    let plan = plan_source(&s, "ef").unwrap();
    plan.apply(&mut s).unwrap();
    assert_eq!(shape(&s), shape(&source));
    let t = &s.project().manifest.tables["customer"];
    assert_eq!(t.db_name.as_deref(), Some("TBL_CUST"));
}
