//! The TypeScript types in `frontend/src/generated` are generated from the
//! Rust payload types. This test fails when the checked-in files are stale
//! (CI runs it on every OS). Regenerate with
//! `KPDB_UPDATE_TYPES=1 cargo test -p kpdb-app --test generated_types`.

use std::path::PathBuf;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("frontend/src/generated")
}

/// Line endings differ on Windows checkouts.
fn norm(s: &str) -> String {
    s.replace("\r\n", "\n")
}

#[test]
fn checked_in_typescript_types_match_the_rust_types() {
    let generated = kpdb_app::typescript_files();
    assert!(generated.len() >= 10, "all payload types are exported");
    if std::env::var_os("KPDB_UPDATE_TYPES").is_some() {
        std::fs::create_dir_all(dir()).unwrap();
        for (name, text) in &generated {
            std::fs::write(dir().join(name), text).unwrap();
        }
        return;
    }
    let mut stale = Vec::new();
    for (name, text) in &generated {
        match std::fs::read_to_string(dir().join(name)) {
            Ok(on_disk) if norm(&on_disk) == norm(text) => {}
            _ => stale.push(name.clone()),
        }
    }
    let mut extra = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir()) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !generated.iter().any(|(g, _)| *g == n) {
                extra.push(n);
            }
        }
    }
    assert!(
        stale.is_empty() && extra.is_empty(),
        "generated TypeScript is stale (stale or missing: {stale:?}, no longer generated: {extra:?}); \
         run `KPDB_UPDATE_TYPES=1 cargo test -p kpdb-app --test generated_types` and commit"
    );
}
