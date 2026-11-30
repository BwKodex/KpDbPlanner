//! A hostile Project (manifest names that try to leave their folder) must
//! not make `validate`, `import`, `sync` or `export` write outside it.
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn outer(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kpdb-hostile-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("proj/db")).unwrap();
    fs::write(
        dir.join("proj/db/a.sql"),
        "CREATE TABLE public.t (id int PRIMARY KEY);\n",
    )
    .unwrap();
    dir
}

fn files(root: &Path) -> BTreeSet<String> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeSet<String>) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                // `/` on every OS, so the `proj/` prefix test below holds on Windows too
                out.insert(
                    p.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(root, root, &mut out);
    out
}

fn run(proj: &Path, args: &[&str]) -> (String, i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_kpdb"))
        .args(args)
        .current_dir(proj)
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        out.status.code().unwrap(),
    )
}

fn outside_proj(root: &Path) -> BTreeSet<String> {
    files(root)
        .into_iter()
        .filter(|f| !f.starts_with("proj/"))
        .collect()
}

#[test]
fn a_source_named_like_a_path_is_rejected_and_writes_nothing_outside() {
    let root = outer("source");
    let proj = root.join("proj");
    fs::write(
        proj.join("kpdb.toml"),
        "format_version = 1\n\n[sources.\"../evil\"]\nkind = \"ddl\"\ndialect = \"postgresql\"\npath = \"db\"\n",
    )
    .unwrap();
    let before = files(&root);

    let (out, code) = run(&proj, &["validate"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("KP0126"), "{out}");

    let (out, code) = run(&proj, &["import", "../evil", "--yes"]);
    assert_ne!(code, 0, "{out}");
    let (out, code) = run(&proj, &["sync", "django", "--yes"]);
    assert_ne!(code, 0, "{out}");

    assert_eq!(files(&root), before, "nothing may be written");
    assert!(outside_proj(&root).is_empty());
}

#[test]
fn a_django_app_label_like_a_path_cannot_place_a_file_outside_the_output_folder() {
    let root = outer("app");
    let proj = root.join("proj");
    fs::write(
        proj.join("kpdb.toml"),
        "format_version = 1\n\n[targets.django]\ndefault_app = \"../escape\"\n\n[tables.t]\ndb_name = \"t\"\n\n[tables.t.fields.id]\ntype = \"integer\"\nprimary_key = true\n",
    )
    .unwrap();
    let out_dir = root.join("proj/out");
    let (out, code) = run(
        &proj,
        &["export", "django", "--out", out_dir.to_str().unwrap()],
    );
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("KP0127"), "{out}");
    assert!(!root.join("proj/escape").exists());
    assert!(!root.join("escape").exists());
}
