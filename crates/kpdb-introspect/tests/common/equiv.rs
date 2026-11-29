//! Comparing a live import with the import of the same schema as DDL.
#![allow(dead_code)]
use kpdb_core::command::Session;
use kpdb_core::import::live::plan_live;
use kpdb_core::import::plan_source;
use kpdb_core::import::ReadResult;
use serde_json::Value;

pub fn project(manifest: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("kpdb.toml"), manifest).unwrap();
    for (p, t) in files {
        let path = dir.path().join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, t).unwrap();
    }
    dir
}

/// The #40 golden fixture's DDL.
pub fn golden_sql(name: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../kpdb-cli/tests/golden")
        .join(name)
        .join("project/db/schema.sql");
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

type Scrub<'a> = &'a dyn Fn(&mut serde_json::Map<String, Value>);

/// Plan the DDL as a `ddl` Source and the live read as a `database` Source
/// of the same Dialect, and return both Plans' changes as sorted JSON, with
/// `scrub` applied to every JSON object of both sides first.
pub fn both(
    dialect: &str,
    ddl: &str,
    read: ReadResult,
    scrub: Scrub<'_>,
) -> (Vec<Value>, Vec<Value>) {
    let ddl_dir = project(
        &format!("format_version = 1\n[sources.shop]\nkind = \"ddl\"\ndialect = \"{dialect}\"\npath = \"db\"\n"),
        &[("db/schema.sql", ddl)],
    );
    let want = plan_source(&Session::open(ddl_dir.path()).unwrap(), "shop").unwrap();
    let live_dir = project(
        &format!("format_version = 1\n[sources.shop]\nkind = \"database\"\ndialect = \"{dialect}\"\nconnection = \"shop\"\n"),
        &[],
    );
    let got = plan_live(&Session::open(live_dir.path()).unwrap(), "shop", read).unwrap();
    assert!(!want.changes.is_empty());
    (changes(&want, scrub), changes(&got, scrub))
}

fn changes(plan: &kpdb_core::plan::Plan, scrub: Scrub<'_>) -> Vec<Value> {
    fn walk(v: &mut Value, scrub: Scrub<'_>) {
        match v {
            Value::Object(m) => {
                scrub(m);
                m.values_mut().for_each(|x| walk(x, scrub));
            }
            Value::Array(a) => a.iter_mut().for_each(|x| walk(x, scrub)),
            _ => {}
        }
    }
    let mut v: Vec<Value> = plan
        .changes
        .iter()
        .map(|c| serde_json::to_value(c).unwrap())
        .collect();
    v.iter_mut().for_each(|x| walk(x, scrub));
    // removing a key reorders the others; compare with sorted keys
    fn sorted(v: Value) -> Value {
        match v {
            Value::Object(m) => {
                let mut es: Vec<(String, Value)> =
                    m.into_iter().map(|(k, x)| (k, sorted(x))).collect();
                es.sort_by(|a, b| a.0.cmp(&b.0));
                Value::Object(es.into_iter().collect())
            }
            Value::Array(a) => Value::Array(a.into_iter().map(sorted).collect()),
            x => x,
        }
    }
    let mut v: Vec<Value> = v.into_iter().map(sorted).collect();
    v.sort_by_key(|c| c.to_string());
    v
}

pub fn assert_same(want: &[Value], got: &[Value]) {
    let show = |v: &[Value]| {
        v.iter()
            .map(|x| serde_json::to_string_pretty(x).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (w, g) = (show(want), show(got));
    if w == g {
        return;
    }
    // the first differing line, with context, instead of two huge strings
    let (wl, gl): (Vec<&str>, Vec<&str>) = (w.lines().collect(), g.lines().collect());
    let at = wl
        .iter()
        .zip(&gl)
        .position(|(a, b)| a != b)
        .unwrap_or(wl.len().min(gl.len()));
    let ctx = |l: &[&str]| l[at.saturating_sub(12)..(at + 4).min(l.len())].join("\n");
    panic!(
        "live differs from DDL at line {at}\n--- DDL\n{}\n--- live\n{}",
        ctx(&wl),
        ctx(&gl)
    );
}
