//! A throwaway PostgreSQL database per test, on the server named by
//! `KPDB_TEST_PG_URL` (e.g. `postgres://postgres:pw@localhost:5432/postgres`).
//! Tests using it are `#[ignore]` and run with `cargo test -- --ignored`.
#![allow(dead_code)]
use std::sync::atomic::{AtomicU32, Ordering};

static N: AtomicU32 = AtomicU32::new(0);

pub fn admin_url() -> String {
    std::env::var("KPDB_TEST_PG_URL")
        .expect("set KPDB_TEST_PG_URL to run the PostgreSQL tests (cargo test -- --ignored)")
}

pub struct TestDb {
    pub url: String,
    name: String,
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
        let mut c = postgres::Client::connect(&admin, postgres::NoTls).unwrap();
        c.batch_execute(&format!("CREATE DATABASE {name}")).unwrap();
        let (base, query) = match admin.split_once('?') {
            Some((b, q)) => (b.to_string(), format!("?{q}")),
            None => (admin.clone(), String::new()),
        };
        let root = base.rsplit_once('/').unwrap().0;
        TestDb {
            url: format!("{root}/{name}{query}"),
            name,
        }
    }

    /// A new database with `sql` run in it.
    pub fn with(sql: &str) -> TestDb {
        let db = TestDb::new();
        db.run(sql);
        db
    }

    pub fn run(&self, sql: &str) {
        let mut c = postgres::Client::connect(&self.url, postgres::NoTls).unwrap();
        c.batch_execute(sql).unwrap();
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        if let Ok(mut c) = postgres::Client::connect(&admin_url(), postgres::NoTls) {
            let _ = c.batch_execute(&format!(
                "DROP DATABASE IF EXISTS {} WITH (FORCE)",
                self.name
            ));
        }
    }
}
