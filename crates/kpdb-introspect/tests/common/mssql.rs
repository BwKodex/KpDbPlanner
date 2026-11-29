//! A throwaway SQL Server database per test, on the server named by
//! `KPDB_TEST_MSSQL_URL` (e.g.
//! `mssql://sa:Passw0rd%21@127.0.0.1:1433?trust_server_certificate=true`).
//! Tests using it are `#[ignore]` and run with `cargo test -- --ignored`.
#![allow(dead_code)]
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_introspect::mssql_reader::parse_location;
use tiberius::Client;
use tokio::net::TcpStream;
use tokio_util::compat::TokioAsyncWriteCompatExt;

static N: AtomicU32 = AtomicU32::new(0);

pub fn admin_url() -> String {
    std::env::var("KPDB_TEST_MSSQL_URL").expect(
        "set KPDB_TEST_MSSQL_URL to run the SQL Server tests (cargo test -- --ignored)",
    )
}

/// Run T-SQL batches (separated by `GO` lines) on `url`.
pub fn run_batches(url: &str, sql: &str) {
    run_list(url, split_go(sql, false));
}

fn run_list(url: &str, batches: Vec<String>) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let config = parse_location(url).unwrap();
        let tcp = TcpStream::connect(config.get_addr()).await.unwrap();
        tcp.set_nodelay(true).unwrap();
        let mut client = Client::connect(config, tcp.compat_write()).await.unwrap();
        for batch in batches {
            client
                .simple_query(&batch)
                .await
                .unwrap_or_else(|e| panic!("{e}\n  in: {batch}"))
                .into_results()
                .await
                .unwrap_or_else(|e| panic!("{e}\n  in: {batch}"));
        }
    });
}

/// Batches of a script: split at lines holding only `GO`. With
/// `skip_server_specific`, `USE`, `CREATE USER` and `GRANT` batches are
/// dropped (the test database is the current one, and the test server has no
/// such login): for the golden DDL fixtures.
pub fn split_go(sql: &str, skip_server_specific: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut flush = |cur: &mut String| {
        let t = cur.trim();
        let up = t.to_uppercase();
        let first = up
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("--") && !l.starts_with("/*"))
            .unwrap_or("");
        let specific = first.starts_with("USE ")
            || first.starts_with("CREATE USER")
            || first.starts_with("GRANT ");
        if !t.is_empty() && !(skip_server_specific && specific) {
            out.push(t.to_string());
        }
        cur.clear();
    };
    for line in sql.lines() {
        if line.trim().eq_ignore_ascii_case("GO") {
            flush(&mut cur);
        } else {
            cur.push_str(line);
            cur.push('\n');
        }
    }
    flush(&mut cur);
    out
}

pub struct TestDb {
    pub url: String,
    pub name: String,
}

impl TestDb {
    /// A new empty database.
    pub fn new() -> TestDb {
        let admin = admin_url();
        let name = format!(
            "kpdb_t_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        );
        run_batches(&admin, &format!("CREATE DATABASE [{name}]"));
        let (base, query) = match admin.split_once('?') {
            Some((b, q)) => (b.to_string(), format!("?{q}")),
            None => (admin.clone(), String::new()),
        };
        TestDb {
            url: format!("{}/{name}{query}", base.trim_end_matches('/')),
            name,
        }
    }

    /// A new database with the script `sql` run in it.
    pub fn with(sql: &str) -> TestDb {
        let db = TestDb::new();
        db.run(sql);
        db
    }

    /// A new database with a golden DDL fixture run in it.
    pub fn with_fixture(sql: &str) -> TestDb {
        let db = TestDb::new();
        run_list(&db.url, split_go(sql, true));
        db
    }

    pub fn run(&self, sql: &str) {
        run_batches(&self.url, sql);
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        // close the connections the test left, then drop
        let _ = std::panic::catch_unwind(|| ());
        let sql = format!(
            "ALTER DATABASE [{n}] SET SINGLE_USER WITH ROLLBACK IMMEDIATE\nGO\nDROP DATABASE [{n}]",
            n = self.name
        );
        let admin = admin_url();
        let _ = std::panic::catch_unwind(|| run_batches(&admin, &sql));
    }
}
