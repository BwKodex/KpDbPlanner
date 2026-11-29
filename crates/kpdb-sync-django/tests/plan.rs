//! A Django project folder imported as a first sync run: Plan, Baseline,
//! expected Project content, and no project code executed.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::Session;
use kpdb_core::plan::Change;
use kpdb_sync_django::{plan_source, Options};

static N: AtomicU32 = AtomicU32::new(0);

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            fs::copy(e.path(), dest).unwrap();
        }
    }
}

/// A Project folder with Source `web` (Django) over a copy of the fixture.
fn project(extra_manifest: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-django-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shop_project"),
        &dir.join("web"),
    );
    fs::write(
        dir.join("kpdb.toml"),
        format!(
            "format_version = 1\n\n[sources.web]\nkind = \"django\"\ndialect = \"postgresql\"\npath = \"web\"\n{extra_manifest}"
        ),
    )
    .unwrap();
    dir
}

#[test]
fn the_first_import_adds_tables_with_marker_ids_and_records_the_source() {
    let dir = project("");
    let mut s = Session::open(&dir).unwrap();
    let plan = plan_source(&s, "web", &Options::default()).unwrap();
    assert!(!plan.has_errors(), "{:?}", plan.diagnostics);
    plan.apply(&mut s).unwrap();
    s.save().unwrap();

    let t = &s.project().manifest.tables;
    let ids: Vec<&str> = t.keys().map(String::as_str).collect();
    // `client` comes from the `kpdb:client` marker; the rest from db names
    assert!(ids.contains(&"client"), "{ids:?}");
    assert!(
        ids.contains(&"shop_order") && ids.contains(&"billing_invoice"),
        "{ids:?}"
    );
    // the abstract base, its child and the vendored venv model are not imported
    assert!(!ids
        .iter()
        .any(|i| i.contains("note") || i.contains("audited") || i.contains("vendored")));
    let client = &t["client"];
    assert_eq!(client.db_name.as_deref(), Some("customer"));
    assert_eq!(client.comment.as_deref(), Some("A paying customer."));
    assert_eq!(
        client.source.as_ref().unwrap().source.as_deref(),
        Some("web")
    );
    let order = &t["shop_order"];
    assert_eq!(order.foreign_keys.len(), 1);
    assert_eq!(
        order.foreign_keys.values().next().unwrap().references,
        "client"
    );
    let inv = &t["billing_invoice"];
    assert_eq!(
        inv.foreign_keys.values().next().unwrap().references,
        "shop_order"
    );

    // a first import is a sync run: the Baseline is written, with the same Ids
    let base = fs::read_to_string(dir.join("sync/web.baseline.toml")).unwrap();
    assert!(base.contains("[objects.client]"), "{base}");
}

#[test]
fn unmapped_constructs_are_in_the_plan_report_and_no_file_is_touched() {
    let dir = project("");
    let before = snapshot(&dir);
    let s = Session::open(&dir).unwrap();
    let plan = plan_source(&s, "web", &Options::default()).unwrap();
    let msgs: Vec<String> = plan.diagnostics.iter().map(|d| d.message.clone()).collect();
    assert!(
        msgs.iter()
            .any(|m| m.contains("Audited") && m.contains("abstract")),
        "{msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| m.contains("Note") && m.contains("inherits")),
        "{msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| m.contains("tags") && m.contains("ManyToManyField")),
        "{msgs:?}"
    );
    assert!(plan.diagnostics.iter().all(|d| d.code.starts_with("KP13")));
    let d = plan
        .diagnostics
        .iter()
        .find(|d| d.message.contains("Audited"))
        .unwrap();
    assert_eq!(d.file.as_deref(), Some("web/billing/models.py"));
    assert!(plan
        .changes
        .iter()
        .any(|c| matches!(c, Change::AddObject(_))));
    // read-only: the Django project is byte for byte what it was (manage.py
    // would have exited non-zero if run, and nothing is written either way)
    assert_eq!(snapshot(&dir), before);
}

fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(d: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        let mut es: Vec<_> = fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        es.sort();
        for p in es {
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push((p.clone(), fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out
}

#[test]
fn a_source_of_another_kind_or_without_a_path_is_an_error() {
    let dir = std::env::temp_dir().join(format!("kpdb-django-bad-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("kpdb.toml"),
        "format_version = 1\n\n[sources.a]\nkind = \"ddl\"\ndialect = \"postgresql\"\npath = \"x\"\n\n[sources.b]\nkind = \"django\"\ndialect = \"postgresql\"\n",
    )
    .unwrap();
    let s = Session::open(&dir).unwrap();
    for name in ["a", "b", "missing"] {
        let err = plan_source(&s, name, &Options::default()).unwrap_err();
        assert!(err.iter().any(|d| d.is_error()), "{name}: {err:?}");
    }
}
