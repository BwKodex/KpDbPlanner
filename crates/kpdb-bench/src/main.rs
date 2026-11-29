//! `kpdb-bench`: generates the synthetic 5,000-Table Project (single and
//! split forms), times the core against the budgets and exits non-zero when
//! one is exceeded.
//!
//! Run in release mode: `cargo run --release -p kpdb-bench` (CI passes
//! `--check`). `--no-check` only prints the numbers.
//!
//! How the budgets were chosen: the product budgets are open < 2 s and
//! apply < 50 ms (spec #18). CI runners are slower and noisier than a
//! developer machine, so the gate uses the product budgets unchanged only
//! because the measured numbers sit well below them (see the table in the
//! commit that introduced this crate). The measured value for each
//! scenario is the best of several repetitions (min), which rejects
//! scheduler noise but still fails when the code is genuinely slower.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use kpdb_bench::{
    generate, group_id, subgroup_id, table_id, Shape, APPLY_BUDGET_MS, OPEN_BUDGET_MS,
};
use kpdb_core::command::{
    AddField, AddForeignKey, AddGroup, AddTable, BulkEditFields, BulkMoveObjects, Command,
    DeleteField, DeleteGroup, DeleteObject, EditField, EditGroup, EditTable, FieldEdit,
    GroupContents, GroupEdit, MoveObject, Session, TableEdit,
};

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Best of `n` runs of `f`.
fn best<T>(n: usize, mut f: impl FnMut() -> T) -> Duration {
    (0..n)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(f());
            t.elapsed()
        })
        .min()
        .expect("n > 0")
}

struct Report {
    failures: Vec<String>,
}

impl Report {
    fn line(&mut self, scenario: &str, took: Duration, budget_ms: Option<u128>) {
        let verdict = match budget_ms {
            Some(b) if took.as_millis() >= b => {
                self.failures.push(format!(
                    "{scenario}: {:.1} ms exceeds the {b} ms budget",
                    ms(took)
                ));
                "OVER BUDGET"
            }
            Some(_) => "ok",
            None => "",
        };
        let budget = budget_ms.map(|b| format!("{b} ms")).unwrap_or_default();
        println!(
            "{scenario:<34} {:>9.2} ms  {budget:>8}  {verdict}",
            ms(took)
        );
    }
}

fn commands() -> Vec<(&'static str, Box<dyn Command>)> {
    // Table t0123 has a parent_id and an f0 comment; t0120 has no parent_id.
    vec![
        (
            "EditField (comment)",
            Box::new(EditField {
                table: table_id(123),
                id: "f0".into(),
                edits: vec![FieldEdit::Comment(Some("changed".into()))],
            }),
        ),
        (
            "AddField",
            Box::new(AddField {
                table: table_id(123),
                id: "extra".into(),
                ty: "string".into(),
                edits: vec![FieldEdit::Length(Some(20))],
            }),
        ),
        (
            "DeleteField",
            Box::new(DeleteField {
                table: table_id(123),
                id: "f1".into(),
            }),
        ),
        (
            "EditTable (display name)",
            Box::new(EditTable {
                id: table_id(2500),
                edits: vec![TableEdit::DisplayName(Some("Renamed".into()))],
            }),
        ),
        (
            "AddTable",
            Box::new(AddTable {
                id: Some("brand_new".into()),
                group: Some(subgroup_id(10, 1)),
                db_name: Some("BrandNew".into()),
                display_name: None,
            }),
        ),
        (
            "MoveObject (to another Group)",
            Box::new(MoveObject {
                id: table_id(700),
                to: Some(subgroup_id(40, 2)),
            }),
        ),
        (
            "DeleteObject (+ references)",
            Box::new(DeleteObject {
                id: table_id(2001),
                remove_references: true,
            }),
        ),
        (
            "BulkEditFields (20 Fields)",
            Box::new(BulkEditFields {
                targets: (0..20)
                    .map(|i| (table_id(100 + i * 37), "f1".to_string()))
                    .collect(),
                edits: vec![FieldEdit::Comment(Some("bulk".into()))],
            }),
        ),
        (
            "BulkMoveObjects (20 Tables)",
            Box::new(BulkMoveObjects {
                ids: (0..20).map(|i| table_id(300 + i * 11)).collect(),
                to: Some(subgroup_id(45, 3)),
            }),
        ),
        (
            "EditGroup (colour)",
            Box::new(EditGroup {
                id: subgroup_id(7, 2),
                edits: vec![GroupEdit::Color(Some("blue".into()))],
            }),
        ),
        (
            "AddGroup",
            Box::new(AddGroup {
                id: "fresh_group".into(),
                parent: Some(group_id(3)),
                display_name: Some("Fresh".into()),
                comment: None,
                color: None,
            }),
        ),
        (
            "DeleteGroup (contents to parent)",
            Box::new(DeleteGroup {
                id: subgroup_id(20, 1),
                contents: GroupContents::MoveToParent,
            }),
        ),
        (
            "AddForeignKey (creates column)",
            Box::new(AddForeignKey {
                table: table_id(120),
                id: "fk_new".into(),
                fields: vec!["parent_id".into()],
                references: table_id(4000),
                references_fields: vec![],
                on_delete: None,
                on_update: None,
                db_name: None,
                create_missing: true,
            }),
        ),
    ]
}

fn run_form(split: bool, report: &mut Report) {
    let form = if split { "split" } else { "single" };
    let dir: PathBuf =
        std::env::temp_dir().join(format!("kpdb-bench-{}-{form}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let t = Instant::now();
    generate(&Shape::full(split), &dir).expect("generate");
    println!("-- {form}: generated in {:.0} ms", ms(t.elapsed()));

    report.line(
        &format!("open ({form})"),
        best(3, || Session::open(&dir).expect("open")),
        Some(OPEN_BUDGET_MS),
    );
    let mut session = Session::open(&dir).expect("open");
    assert!(
        !session.diagnostics().iter().any(|d| d.is_error()),
        "synthetic Project must validate: {:?}",
        session.diagnostics().iter().take(3).collect::<Vec<_>>()
    );

    // Impact lists go through the same budget as a command.
    report.line(
        &format!("impact ({form})"),
        best(5, || session.impact(&table_id(4000))),
        Some(APPLY_BUDGET_MS),
    );

    let only = std::env::args().skip_while(|a| a != "--only").nth(1);
    for (name, cmd) in commands() {
        if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) {
            continue;
        }
        // Apply is measured as the best of: apply, undo, redo, undo.
        let t = Instant::now();
        session
            .apply(cmd.as_ref())
            .unwrap_or_else(|r| panic!("{name} rejected: {:?}", r.diagnostics));
        let apply = t.elapsed();
        let t = Instant::now();
        session.undo().expect("undo");
        let undo = t.elapsed();
        let t = Instant::now();
        session.redo().expect("redo");
        let redo = t.elapsed();
        session.undo().expect("undo");
        report.line(
            &format!("apply {name} ({form})"),
            apply,
            Some(APPLY_BUDGET_MS),
        );
        report.line(&format!("  undo ({form})"), undo, Some(APPLY_BUDGET_MS));
        report.line(&format!("  redo ({form})"), redo, Some(APPLY_BUDGET_MS));
    }
    let _ = group_id(0);
    let _ = std::fs::remove_dir_all(&dir);
}

fn main() {
    let check = !std::env::args().any(|a| a == "--no-check");
    if cfg!(debug_assertions) {
        eprintln!("warning: debug build; budgets apply to release builds only");
    }
    let mut report = Report {
        failures: Vec::new(),
    };
    for split in [false, true] {
        run_form(split, &mut report);
    }
    if check && !report.failures.is_empty() {
        eprintln!("\nperformance budgets exceeded:");
        for f in &report.failures {
            eprintln!("  {f}");
        }
        std::process::exit(1);
    }
}
