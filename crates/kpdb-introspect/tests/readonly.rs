//! Only read queries may ever reach a database.
use kpdb_introspect::readonly::{check, Engine};

#[test]
fn reads_pass_and_writes_are_refused() {
    for ok in [
        "SELECT 1",
        "  select * from pg_class where relname = 'a;b'",
        "WITH x AS (SELECT 1) SELECT * FROM x;",
        "SHOW server_version",
        "-- note\nSELECT 1",
        "/* c */ select 'DROP TABLE x'",
    ] {
        assert!(check(Engine::Postgres, ok).is_ok(), "{ok}");
    }
    for bad in [
        "INSERT INTO t VALUES (1)",
        "UPDATE t SET a = 1",
        "DELETE FROM t",
        "DROP TABLE t",
        "CREATE TABLE t (a int)",
        "TRUNCATE t",
        "SELECT 1; DROP TABLE t",
        "WITH d AS (DELETE FROM t RETURNING *) SELECT * FROM d",
        "SELECT * INTO newt FROM t",
        "COPY t TO '/tmp/x'",
        "SET default_transaction_read_only = off",
        "CALL p()",
        "SELECT pg_terminate_backend(1)",
        "",
    ] {
        assert!(check(Engine::Postgres, bad).is_err(), "{bad}");
    }
}

#[test]
fn sqlite_pragmas_are_read_only_ones_only() {
    for ok in [
        "SELECT name FROM sqlite_schema",
        "PRAGMA table_xinfo('a')",
        "PRAGMA foreign_key_list(\"a\")",
    ] {
        assert!(check(Engine::Sqlite, ok).is_ok(), "{ok}");
    }
    for bad in [
        "PRAGMA journal_mode = DELETE",
        "PRAGMA writable_schema = 1",
        "PRAGMA user_version = 3",
        "ATTACH DATABASE 'x' AS y",
        "VACUUM",
        "REPLACE INTO t VALUES (1)",
    ] {
        assert!(check(Engine::Sqlite, bad).is_err(), "{bad}");
    }
}
