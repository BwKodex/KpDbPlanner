//! Only read queries may ever reach a database.
use kpdb_introspect::readonly::{check, Dialect};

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
        assert!(check(Dialect::Postgres, ok).is_ok(), "{ok}");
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
        assert!(check(Dialect::Postgres, bad).is_err(), "{bad}");
    }
}

#[test]
fn sqlite_pragmas_are_read_only_ones_only() {
    for ok in [
        "SELECT name FROM sqlite_schema",
        "PRAGMA table_xinfo('a')",
        "PRAGMA foreign_key_list(\"a\")",
    ] {
        assert!(check(Dialect::Sqlite, ok).is_ok(), "{ok}");
    }
    for bad in [
        "PRAGMA journal_mode = DELETE",
        "PRAGMA writable_schema = 1",
        "PRAGMA user_version = 3",
        "ATTACH DATABASE 'x' AS y",
        "VACUUM",
        "REPLACE INTO t VALUES (1)",
    ] {
        assert!(check(Dialect::Sqlite, bad).is_err(), "{bad}");
    }
}

#[test]
fn postgres_file_network_and_sleep_functions_are_refused() {
    for bad in [
        "SELECT pg_read_file('/etc/passwd')",
        "SELECT pg_read_binary_file('/etc/passwd')",
        "SELECT * FROM pg_ls_dir('/')",
        "SELECT * FROM pg_stat_file('/etc/passwd')",
        "SELECT * FROM pg_ls_logdir()",
        "SELECT lo_get(1)",
        "SELECT * FROM dblink('host=x', 'select 1') AS t(a int)",
        "SELECT dblink_exec('host=x', 'drop table t')",
        "SELECT query_to_xml('select 1', true, true, '')",
        "SELECT table_to_xml('t', true, true, '')",
        "SELECT cursor_to_xml('c', 1, true, true, '')",
        "SELECT pg_sleep(100)",
        "SELECT pg_sleep_for('5 minutes')",
    ] {
        assert!(check(Dialect::Postgres, bad).is_err(), "{bad}");
    }
}

#[test]
fn harmless_identifiers_and_functions_are_not_refused() {
    for ok in [
        "SELECT replace(relname, 'a', 'b') FROM pg_class",
        "SELECT REPLACE (relname, 'a', 'b') FROM pg_class",
        "SELECT \"lock\", \"into\", \"copy\" FROM t",
        "SELECT c.lock, c.analyze, c.begin, c.copy, c.do FROM t c",
        "SELECT 1 AS do, 2 AS begin, 3 AS lock FROM t",
        "SELECT a.copy FROM t AS a",
        "SELECT lock.x FROM t AS lock",
        "SELECT lock_timeout FROM t",
    ] {
        assert!(check(Dialect::Postgres, ok).is_ok(), "{ok}");
    }
}

#[test]
fn ambiguous_words_stay_refused_where_they_could_write() {
    for bad in [
        "SELECT * INTO newt FROM t",
        "SELECT 1 FROM t WHERE x = 1 LOCK TABLE t",
        "WITH r AS (REPLACE INTO t VALUES (1)) SELECT 1",
        "SELECT 1 FOR UPDATE",
        "SELECT x FROM t COPY t TO '/tmp/x'",
        "SELECT 1 ANALYZE t",
        "SELECT 1 BEGIN",
        "SELECT 1 DO x",
        "SELECT replace INTO t FROM x",
    ] {
        assert!(check(Dialect::Postgres, bad).is_err(), "{bad}");
    }
}
