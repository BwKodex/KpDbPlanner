//! The published JSON Schema (seam: kpdb_core::schema + the golden fixtures).

use std::fs;
use std::path::{Path, PathBuf};

use kpdb_core::schema;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn valid_against(schema: &serde_json::Value, toml_src: &str) -> bool {
    let instance: serde_json::Value = toml_edit::de::from_str(toml_src).unwrap();
    jsonschema::validator_for(schema)
        .unwrap()
        .is_valid(&instance)
}

#[test]
fn schema_is_published_for_the_current_version_and_refused_for_unknown_ones() {
    let current = schema::schema_for(kpdb_core::project::CURRENT_FORMAT_VERSION).unwrap();
    assert_eq!(current["type"], "object");
    assert!(current["properties"]["format_version"].is_object());
    assert!(current["properties"]["generator"].is_object());
    assert!(schema::schema_for(0).is_none());
    assert!(schema::schema_for(kpdb_core::project::CURRENT_FORMAT_VERSION + 1).is_none());
}

/// CI gate: the checked-in schema files must equal what the Rust types
/// generate. Regenerate with `BLESS=1 cargo test -p kpdb-core --test schema`.
#[test]
fn checked_in_schema_is_up_to_date() {
    let v = kpdb_core::project::CURRENT_FORMAT_VERSION;
    let path = repo_root().join(format!("schema/format-v{v}.schema.json"));
    let generated = schema::generate_pretty();
    if std::env::var_os("BLESS").is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &generated).unwrap();
    }
    let on_disk = fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        on_disk == generated,
        "{} is stale; run `BLESS=1 cargo test -p kpdb-core --test schema`",
        path.display()
    );
}

#[test]
fn every_clean_single_file_fixture_satisfies_the_schema() {
    let schema = schema::schema_for(1).unwrap();
    let golden = repo_root().join("crates/kpdb-cli/tests/golden");
    let mut checked = 0;
    for case in fs::read_dir(golden).unwrap() {
        let manifest = case.unwrap().path().join("project/kpdb.toml");
        let Ok(src) = fs::read_to_string(&manifest) else {
            continue;
        };
        let dir = manifest.parent().unwrap();
        if kpdb_core::split::is_split(dir) {
            continue;
        }
        if toml_edit::de::from_str::<serde_json::Value>(&src).is_err() {
            continue; // not TOML at all: validate reports a syntax error
        }
        let opened = kpdb_core::open(dir);
        // Schema rejects  =>  validate reports an error.
        if !valid_against(&schema, &src) {
            assert!(
                opened.has_errors(),
                "{}: schema rejects, validate accepts",
                manifest.display()
            );
        }
        // validate finds no errors  =>  schema accepts.
        if !opened.has_errors() {
            assert!(valid_against(&schema, &src), "{}", manifest.display());
            checked += 1;
        }
    }
    assert!(checked > 10, "only {checked} fixtures checked");
}

#[test]
fn shape_errors_are_rejected_by_both_schema_and_validate() {
    let schema = schema::schema_for(1).unwrap();
    for src in [
        "format_version = 1\n[tables.t.fields.a]\ntype = 5\n",
        "format_version = 1\n[tables.t]\nprimary_key = \"id\"\n",
        "format_version = \"one\"\n",
        "name = \"no version\"\n",
    ] {
        assert!(!valid_against(&schema, src), "{src}");
        assert!(
            kpdb_core::open_source("kpdb.toml", src).has_errors(),
            "{src}"
        );
    }
}

#[test]
fn unknown_and_extension_keys_pass_the_schema() {
    let schema = schema::schema_for(1).unwrap();
    assert!(valid_against(
        &schema,
        "format_version = 1\nx-mine = 1\nsurprise = [1, 2]\n"
    ));
}
