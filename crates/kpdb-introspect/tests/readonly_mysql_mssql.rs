//! The read-only guard for the MySQL/MariaDB and MSSQL readers.
use kpdb_introspect::readonly::{check, Dialect};

#[test]
fn mysql_reads_pass_and_writes_are_refused() {
    for ok in [
        "SELECT TABLE_NAME FROM information_schema.TABLES WHERE TABLE_SCHEMA = 'a;b'",
        "SHOW VARIABLES LIKE 'version'",
        "select `update`, `drop` from t",
        "SELECT 'it\\'s; DROP TABLE t'",
        // the backslash escapes the quote: all of this is one string
        "SELECT 'a\\'; DROP TABLE t; --'",
        "SELECT 1 # DROP TABLE t",
        "SELECT 1 -- DROP TABLE t",
    ] {
        assert!(check(Dialect::Mysql, ok).is_ok(), "{ok}");
    }
    for bad in [
        "INSERT INTO t VALUES (1)",
        "SELECT 1 INTO OUTFILE '/tmp/x'",
        "SELECT * FROM t FOR UPDATE",
        "SELECT * FROM t LOCK IN SHARE MODE",
        "SELECT GET_LOCK('a', 1)",
        "SELECT SLEEP(100)",
        "SELECT LOAD_FILE('/etc/passwd')",
        "SET GLOBAL read_only = 0",
        // executable comments run as SQL in MySQL and MariaDB
        "SELECT 1 /*!50000 ; DROP TABLE t */",
        "SELECT 1 /*M!100000 ; DROP TABLE t */",
        // `--` is only a comment when whitespace follows: this is 1-(-1)
        // and then a second statement on the same line
        "SELECT 1--1; DROP TABLE t",
        // an escaped backslash does end the string
        "SELECT 'a\\\\'; DROP TABLE t",
    ] {
        assert!(check(Dialect::Mysql, bad).is_err(), "{bad}");
    }
}

#[test]
fn mssql_reads_pass_and_writes_are_refused() {
    for ok in [
        "SELECT name FROM sys.tables WHERE name = N'a;b'",
        "SELECT [update], [drop] FROM [dbo].[Order]",
        "WITH x AS (SELECT 1 AS a) SELECT a FROM x",
        "SELECT [a]]b] FROM t",
    ] {
        assert!(check(Dialect::Mssql, ok).is_ok(), "{ok}");
    }
    for bad in [
        "EXEC sp_who",
        "SELECT 1 EXEC xp_cmdshell 'dir'",
        "SELECT 1 DROP TABLE t",
        "SELECT * INTO #t FROM sys.tables",
        "SELECT * FROM OPENROWSET('SQLNCLI', 'x', 'select 1')",
        "WAITFOR DELAY '00:01:00'",
        "SELECT 1; SHUTDOWN",
        "USE master",
        "SET NOCOUNT OFF",
        "DECLARE @x int",
        "SELECT 1 KILL 5",
        "BULK INSERT t FROM 'f'",
        "",
    ] {
        assert!(check(Dialect::Mssql, bad).is_err(), "{bad}");
    }
}

#[test]
fn mssql_and_mysql_file_and_network_reads_are_refused() {
    for bad in [
        "SELECT * FROM OPENJSON('[1]')",
        "SELECT * FROM OPENQUERY(srv, 'select 1')",
        "SELECT * FROM OPENDATASOURCE('SQLNCLI', 'Data Source=x').db.dbo.t",
        "SELECT * FROM sys.fn_get_audit_file('x', default, default)",
        "SELECT xp_dirtree",
        "SELECT * FROM fn_xe_file_target_read_file('x', null, null, null)",
    ] {
        assert!(check(Dialect::Mssql, bad).is_err(), "{bad}");
    }
    for bad in [
        "SELECT LOAD_FILE('/etc/passwd')",
        "SELECT SLEEP(10)",
        "SELECT BENCHMARK(1000000, MD5('a'))",
        "SELECT 1 INTO OUTFILE '/tmp/x'",
        "SELECT 1 INTO DUMPFILE '/tmp/x'",
    ] {
        assert!(check(Dialect::Mysql, bad).is_err(), "{bad}");
    }
}
