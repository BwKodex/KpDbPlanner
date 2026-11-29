//! A throwaway MySQL or MariaDB database per test, on the server named by
//! `KPDB_TEST_MYSQL_URL` / `KPDB_TEST_MARIADB_URL` (e.g.
//! `mysql://root:pw@127.0.0.1:3306`). Tests using it are `#[ignore]` and run
//! with `cargo test -- --ignored`.
#![allow(dead_code)]
use std::sync::atomic::{AtomicU32, Ordering};

use mysql::prelude::Queryable;

static N: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, PartialEq)]
pub enum Server {
    Mysql,
    Mariadb,
}

impl Server {
    pub fn var(self) -> &'static str {
        match self {
            Server::Mysql => "KPDB_TEST_MYSQL_URL",
            Server::Mariadb => "KPDB_TEST_MARIADB_URL",
        }
    }
    pub fn admin_url(self) -> String {
        std::env::var(self.var()).unwrap_or_else(|_| {
            panic!(
                "set {} to run the live tests (cargo test -- --ignored)",
                self.var()
            )
        })
    }
}

pub struct TestDb {
    pub url: String,
    pub name: String,
    server: Server,
}

fn conn(url: &str) -> mysql::Conn {
    mysql::Conn::new(mysql::Opts::from_url(url).unwrap()).unwrap()
}

impl TestDb {
    /// A new empty database.
    pub fn new(server: Server) -> TestDb {
        let admin = server.admin_url();
        let name = format!(
            "kpdb_t_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        );
        conn(&admin)
            .query_drop(format!("CREATE DATABASE `{name}`"))
            .unwrap();
        TestDb {
            url: format!("{}/{name}", admin.trim_end_matches('/')),
            name,
            server,
        }
    }

    /// A new database with `sql` run in it.
    pub fn with(server: Server, sql: &str) -> TestDb {
        let db = TestDb::new(server);
        db.run(sql);
        db
    }

    /// Run a script of statements (`DELIMITER` lines honoured; `GRANT`
    /// statements are skipped, they name accounts the test server lacks).
    pub fn run(&self, sql: &str) {
        let mut c = conn(&self.url);
        for stmt in split_statements(sql) {
            if stmt.trim_start().to_uppercase().starts_with("GRANT") {
                continue;
            }
            c.query_drop(&stmt)
                .unwrap_or_else(|e| panic!("{e}\n  in: {stmt}"));
        }
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let _ = conn(&self.server.admin_url()).query_drop(format!(
            "DROP DATABASE IF EXISTS `{}`",
            self.name
        ));
    }
}

/// Split a script at `;` (or whatever `DELIMITER` says), outside quotes and
/// comments; the way the `mysql` client does for a dump.
pub fn split_statements(sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut delim = ";".to_string();
    let mut cur = String::new();
    for line in sql.split_inclusive('\n') {
        if cur.trim().is_empty() {
            if let Some(d) = line.trim().strip_prefix("DELIMITER ") {
                delim = d.trim().to_string();
                cur.clear();
                continue;
            }
        }
        if line.trim_start().starts_with("--") && !in_quote(&cur) {
            continue;
        }
        cur.push_str(line);
        if cur.trim_end().ends_with(&delim) && !in_quote(&cur) {
            let t = cur.trim_end();
            let t = t[..t.len() - delim.len()].trim().to_string();
            if !t.is_empty() && !is_comment_only(&t) {
                out.push(t);
            }
            cur.clear();
        }
    }
    let t = cur.trim().to_string();
    if !t.is_empty() && !is_comment_only(&t) {
        out.push(t);
    }
    out
}

fn is_comment_only(s: &str) -> bool {
    s.lines().all(|l| {
        let l = l.trim();
        l.is_empty() || l.starts_with("--")
    })
}

fn in_quote(s: &str) -> bool {
    let mut q: Option<char> = None;
    let mut esc = false;
    for c in s.chars() {
        match q {
            Some(x) => {
                if esc {
                    esc = false;
                } else if c == '\\' && x != '`' {
                    esc = true;
                } else if c == x {
                    q = None;
                }
            }
            None if matches!(c, '\'' | '"' | '`') => q = Some(c),
            None => {}
        }
    }
    q.is_some()
}
