//! A synthetic database of about 5,000 tables: batching, progress, cancel.
mod common;

use common::*;
use kpdb_introspect::postgres_reader::PostgresReader;
use kpdb_introspect::sqlite_reader::SqliteReader;
use kpdb_introspect::{
    CancelToken, CatalogReader, Control, IntrospectError, Progress, ReadOptions,
};

const TABLES: usize = 5000;

#[test]
fn five_thousand_tables_import_in_batches_with_progress() {
    let dir = tempfile::tempdir().unwrap();
    let db = sqlite_db(dir.path(), &synthetic_sqlite_sql(TABLES));
    let mut events = Vec::new();
    let cancel = CancelToken::new();
    let mut on_progress = |p: &Progress| events.push(p.clone());
    let r = SqliteReader::open(&db)
        .unwrap()
        .read(
            &ReadOptions::default(),
            &mut Control {
                cancel: &cancel,
                progress: &mut on_progress,
            },
        )
        .unwrap();
    assert_eq!(r.model.objects.len(), TABLES + 1, "tables and the view");
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    assert_eq!(events[0], Progress::Listed { total: TABLES + 1 });
    // batches of 500: ten rounds plus the last, one table over
    let reads: Vec<(usize, usize)> = events
        .iter()
        .filter_map(|e| match e {
            Progress::Reading { done, total } => Some((*done, *total)),
            _ => None,
        })
        .collect();
    assert_eq!(reads.len(), 11);
    assert_eq!(reads.last(), Some(&(TABLES + 1, TABLES + 1)));
    assert!(reads.windows(2).all(|w| w[0].0 < w[1].0), "monotonic");
}

#[test]
fn cancelling_stops_the_read_and_returns_no_result() {
    let dir = tempfile::tempdir().unwrap();
    let db = sqlite_db(dir.path(), &synthetic_sqlite_sql(TABLES));
    let cancel = CancelToken::new();
    let mut last = 0;
    let mut on_progress = |p: &Progress| {
        if let Progress::Reading { done, .. } = p {
            last = *done;
            if *done >= 1000 {
                cancel.cancel();
            }
        }
    };
    let r = SqliteReader::open(&db).unwrap().read(
        &ReadOptions::default(),
        &mut Control {
            cancel: &cancel,
            progress: &mut on_progress,
        },
    );
    assert_eq!(r.unwrap_err(), IntrospectError::Cancelled);
    assert_eq!(last, 1000, "stopped at the first check after the cancel");
}

#[test]
#[ignore = "needs KPDB_TEST_PG_URL"]
fn five_thousand_postgresql_tables_import_in_batches_and_cancel_cleanly() {
    let mut sql = String::new();
    for i in 0..TABLES {
        let fk = if i > 0 {
            format!(", prev_id integer REFERENCES t{:04} (id)", i - 1)
        } else {
            String::new()
        };
        sql.push_str(&format!(
            "CREATE TABLE t{i:04} (id serial PRIMARY KEY, name varchar(40) NOT NULL, note text{fk});\n"
        ));
    }
    // in chunks: one transaction of 5,000 CREATEs runs out of lock slots
    let db = common::pg::TestDb::new();
    let lines: Vec<&str> = sql.lines().collect();
    for chunk in lines.chunks(200) {
        db.run(&chunk.join("\n"));
    }

    let cancel = CancelToken::new();
    let mut events = Vec::new();
    let mut on_progress = |p: &Progress| events.push(p.clone());
    let started = std::time::Instant::now();
    let r = PostgresReader::connect(&db.url)
        .unwrap()
        .read(
            &ReadOptions::default(),
            &mut Control {
                cancel: &cancel,
                progress: &mut on_progress,
            },
        )
        .unwrap();
    assert_eq!(r.model.objects.len(), TABLES);
    assert!(r.diagnostics.is_empty(), "{:?}", &r.diagnostics[..1]);
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
    assert_eq!(events[0], Progress::Listed { total: TABLES });
    assert_eq!(
        events.len(),
        1 + 1 + 10,
        "listing, enums/sequences, ten batches"
    );

    // cancel half way: no result, and the same reader can still be used
    let cancel = CancelToken::new();
    let mut on_progress = |p: &Progress| {
        if matches!(p, Progress::Reading { done, .. } if *done >= 2000) {
            cancel.cancel();
        }
    };
    let mut reader = PostgresReader::connect(&db.url).unwrap();
    let r = reader.read(
        &ReadOptions::default(),
        &mut Control {
            cancel: &cancel,
            progress: &mut on_progress,
        },
    );
    assert_eq!(r.unwrap_err(), IntrospectError::Cancelled);
    assert!(reader.session_is_read_only().unwrap());
}
