//! `kpdb-bench`: generates the synthetic 5,000-Table Project (single and
//! split forms, with and without a Layout), times the core against the
//! budgets and exits non-zero when one is exceeded.
//!
//! Run in release mode: `cargo run --release -p kpdb-bench` (CI does exactly
//! that). `--no-check` only prints the numbers; `--only <text>` runs the
//! commands whose name contains `<text>`.
//!
//! # Budgets and how the gate thresholds were chosen
//!
//! The product budgets (spec #18, issue #28) are: open < 2 s, apply (and
//! undo and redo) < 50 ms, on 5,000 Tables and 50,000 Fields.
//!
//! * `open` and ordinary commands are gated at exactly the product budget.
//!   Measured on a 2023 laptop (release): open 0.25-0.35 s, ordinary
//!   commands 0.6-3 ms, 20-Object bulk edits 12-25 ms, so the gate has a
//!   6x (open) and 16x+ (commands) margin before runner noise matters. Before
//!   this work they were 0.18-0.22 s and 165-390 ms, so a regression to
//!   whole-Project work fails the build.
//! * Commands that touch a whole Layout (moving an Object between Groups,
//!   collapsing a Group, a drag step) measured 17-44 ms before #53 and 9-14 ms
//!   after (release, 2023 laptop, same machine and conditions: the Layout is
//!   parsed once and cached, no quadratic Group scans, one resolution per
//!   command). The product budget (50 ms) is judged on that laptop, where they
//!   keep 3.5x headroom or more. The CI gate is 75 ms: a shared Ubuntu runner
//!   measured `MoveObject` to another Group at 50.3 ms (14 ms here, 3.6x
//!   slower) and failed a 50 ms gate by 0.3 ms. 75 ms still fails on the
//!   regression this gate exists for: before #53 that command took 44-56 ms
//!   here, so 110 ms and up on the runner.
//! * Bulk commands that move many Objects (20 Tables; deleting a Group with
//!   125 Tables) are gated at 125 ms. With a Layout they resolve it once per
//!   command since #53 (they re-resolved it per moved Object and took
//!   0.52-0.64 s): 25-35 ms locally. Moving 20 Tables between files of a
//!   split Project is bulk work even with no Layout (24 ms here; 55 ms on the
//!   runner, over a 50 ms gate), so it has the bulk gate in both forms. The
//!   gate is 3.5x the local figure, far below the 0.5 s a regression to
//!   per-Object resolution costs.
//! * Every measurement is the best (minimum) of several repetitions, which
//!   rejects scheduler noise but still fails when the code is genuinely
//!   slower.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use kpdb_bench::{
    generate, group_id, subgroup_id, table_id, Shape, APPLY_BUDGET_MS, BULK_LAYOUT_BUDGET_MS,
    LAYOUT_BUDGET_MS, OPEN_BUDGET_MS,
};
use kpdb_core::command::{
    AddField, AddForeignKey, AddGroup, AddTable, BulkEditFields, BulkMoveObjects, Command,
    DeleteField, DeleteGroup, DeleteObject, EditField, EditGroup, EditTable, FieldEdit,
    GroupContents, GroupEdit, MoveNode, MoveObject, Session, SetCollapsed, TableEdit,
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

#[derive(Clone, Copy, PartialEq)]
enum Tier {
    /// Gated at the product budget.
    Budget,
    /// Touches a whole Layout: gated at `LAYOUT_BUDGET_MS`.
    Layout,
    /// Bulk Layout work: gated at `BULK_LAYOUT_BUDGET_MS`.
    BulkLayout,
}

struct Report {
    failures: Vec<String>,
}

impl Report {
    fn line(&mut self, scenario: &str, took: Duration, limit_ms: Option<u128>, note: &str) {
        let verdict = match limit_ms {
            Some(b) if took.as_millis() >= b => {
                self.failures.push(format!(
                    "{scenario}: {:.1} ms exceeds the {b} ms budget",
                    ms(took)
                ));
                "OVER BUDGET"
            }
            Some(_) => "ok",
            None => note,
        };
        let budget = limit_ms.map(|b| format!("{b} ms")).unwrap_or_default();
        println!(
            "{scenario:<46} {:>9.2} ms  {budget:>8}  {verdict}",
            ms(took)
        );
    }

    fn tiered(&mut self, scenario: &str, took: Duration, tier: Tier) {
        match tier {
            Tier::Budget => self.line(scenario, took, Some(APPLY_BUDGET_MS), ""),
            Tier::Layout => self.line(scenario, took, Some(LAYOUT_BUDGET_MS), ""),
            Tier::BulkLayout => self.line(scenario, took, Some(BULK_LAYOUT_BUDGET_MS), ""),
        }
    }
}

struct Scenario {
    name: &'static str,
    cmd: Box<dyn Command>,
    /// Only run when the Project has a Layout.
    needs_layout: bool,
    /// Tier with a Layout present.
    tier_with_layout: Tier,
    /// Tier with no Layout (`Budget` unless the command is bulk work).
    tier_without_layout: Tier,
}

fn scenario(name: &'static str, cmd: impl Command + 'static) -> Scenario {
    Scenario {
        name,
        cmd: Box::new(cmd),
        needs_layout: false,
        tier_with_layout: Tier::Budget,
        tier_without_layout: Tier::Budget,
    }
}

fn scenarios() -> Vec<Scenario> {
    // Table t0123 has a parent_id and an f0 comment; t0120 has no parent_id.
    let mut v = vec![
        scenario(
            "EditField (comment)",
            EditField {
                table: table_id(123),
                id: "f0".into(),
                edits: vec![FieldEdit::Comment(Some("changed".into()))],
            },
        ),
        scenario(
            "AddField",
            AddField {
                table: table_id(123),
                id: "extra".into(),
                ty: "string".into(),
                edits: vec![FieldEdit::Length(Some(20))],
            },
        ),
        scenario(
            "DeleteField",
            DeleteField {
                table: table_id(123),
                id: "f1".into(),
            },
        ),
        scenario(
            "EditTable (display name)",
            EditTable {
                id: table_id(2500),
                edits: vec![TableEdit::DisplayName(Some("Renamed".into()))],
            },
        ),
        scenario(
            "AddTable",
            AddTable {
                id: Some("brand_new".into()),
                group: Some(subgroup_id(10, 1)),
                db_name: Some("BrandNew".into()),
                display_name: None,
            },
        ),
        scenario(
            "DeleteObject (+ references)",
            DeleteObject {
                id: table_id(2001),
                remove_references: true,
            },
        ),
        scenario(
            "BulkEditFields (20 Fields in 20 places)",
            BulkEditFields {
                targets: (0..20)
                    .map(|i| (table_id(100 + i * 37), "f1".to_string()))
                    .collect(),
                edits: vec![FieldEdit::Comment(Some("bulk".into()))],
            },
        ),
        scenario(
            "EditGroup (colour)",
            EditGroup {
                id: subgroup_id(7, 2),
                edits: vec![GroupEdit::Color(Some("blue".into()))],
            },
        ),
        scenario(
            "AddGroup",
            AddGroup {
                id: "fresh_group".into(),
                parent: Some(group_id(3)),
                display_name: Some("Fresh".into()),
                comment: None,
                color: None,
            },
        ),
        scenario(
            "AddForeignKey (creates column)",
            AddForeignKey {
                table: table_id(120),
                id: "fk_new".into(),
                fields: vec!["parent_id".into()],
                references: table_id(4000),
                references_fields: vec![],
                on_delete: None,
                on_update: None,
                db_name: None,
                create_missing: true,
            },
        ),
    ];
    let layout = |mut s: Scenario, tier| {
        s.tier_with_layout = tier;
        s
    };
    // bulk work stays bulk work without a Layout
    let bulk = |mut s: Scenario| {
        s.tier_without_layout = Tier::BulkLayout;
        s
    };
    v.push(layout(
        scenario(
            "MoveObject (to another Group)",
            MoveObject {
                id: table_id(700),
                to: Some(subgroup_id(40, 2)),
            },
        ),
        Tier::Layout,
    ));
    v.push(layout(
        bulk(scenario(
            "BulkMoveObjects (20 Tables)",
            BulkMoveObjects {
                ids: (0..20).map(|i| table_id(300 + i * 11)).collect(),
                to: Some(subgroup_id(45, 3)),
            },
        )),
        Tier::BulkLayout,
    ));
    v.push(layout(
        scenario(
            "DeleteGroup (125 Tables move to parent)",
            DeleteGroup {
                id: subgroup_id(20, 1),
                contents: GroupContents::MoveToParent,
            },
        ),
        Tier::BulkLayout,
    ));
    for (name, cmd) in [
        (
            "MoveNode (drag one Table in the Layout)",
            Box::new(MoveNode::new("main", &table_id(900), 640, 480)) as Box<dyn Command>,
        ),
        (
            "SetCollapsed (one Group in the Layout)",
            Box::new(SetCollapsed::new(
                "main",
                &[subgroup_id(12, 1).as_str()],
                true,
            )),
        ),
    ] {
        v.push(Scenario {
            name,
            cmd,
            needs_layout: true,
            tier_with_layout: Tier::Layout,
            tier_without_layout: Tier::Budget,
        });
    }
    v
}

fn run_variant(split: bool, layout: bool, only: Option<&str>, report: &mut Report) {
    let form = if split { "split" } else { "single" };
    let lay = if layout { "layout" } else { "no layout" };
    let tag = format!("{form}, {lay}");
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "kpdb-bench-{}-{form}-{}",
        std::process::id(),
        layout as u8
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let shape = Shape {
        layout,
        ..Shape::full(split)
    };
    let t = Instant::now();
    generate(&shape, &dir).expect("generate");
    println!("-- {tag}: generated in {:.0} ms", ms(t.elapsed()));

    report.line(
        &format!("open ({tag})"),
        best(3, || Session::open(&dir).expect("open")),
        Some(OPEN_BUDGET_MS),
        "",
    );
    let mut session = Session::open(&dir).expect("open");
    assert!(
        session.diagnostics().is_empty(),
        "the synthetic Project must validate cleanly: {:?}",
        session.diagnostics().iter().take(3).collect::<Vec<_>>()
    );

    // Impact lists and foreign key checks read the index.
    report.line(
        &format!("impact of a Table ({tag})"),
        best(5, || session.impact(&table_id(4000))),
        Some(APPLY_BUDGET_MS),
        "",
    );
    if layout {
        report.line(
            &format!("resolve the Layout ({tag})"),
            best(3, || session.layout()),
            Some(LAYOUT_BUDGET_MS),
            "",
        );
    }

    for s in scenarios() {
        if (s.needs_layout && !layout) || only.is_some_and(|o| !s.name.contains(o)) {
            continue;
        }
        let tier = if layout {
            s.tier_with_layout
        } else {
            s.tier_without_layout
        };
        // apply, undo, redo, undo; then once more: best of two each
        let mut apply = Duration::MAX;
        let mut undo = Duration::MAX;
        let mut redo = Duration::MAX;
        for round in 0..2 {
            let t = Instant::now();
            session
                .apply(s.cmd.as_ref())
                .unwrap_or_else(|r| panic!("{} rejected: {:?}", s.name, r.diagnostics));
            apply = apply.min(t.elapsed());
            let t = Instant::now();
            session.undo().expect("undo");
            undo = undo.min(t.elapsed());
            if round == 0 {
                let t = Instant::now();
                session.redo().expect("redo");
                redo = redo.min(t.elapsed());
                session.undo().expect("undo");
            }
        }
        report.tiered(&format!("apply {} ({tag})", s.name), apply, tier);
        report.tiered(&format!("  undo ({tag})"), undo, tier);
        report.tiered(&format!("  redo ({tag})"), redo, tier);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn main() {
    let check = !std::env::args().any(|a| a == "--no-check");
    let only = std::env::args().skip_while(|a| a != "--only").nth(1);
    if cfg!(debug_assertions) {
        eprintln!("warning: debug build; budgets apply to release builds only");
    }
    let mut report = Report {
        failures: Vec::new(),
    };
    for split in [false, true] {
        for layout in [false, true] {
            run_variant(split, layout, only.as_deref(), &mut report);
        }
    }
    if check && !report.failures.is_empty() {
        eprintln!("\nperformance budgets exceeded:");
        for f in &report.failures {
            eprintln!("  {f}");
        }
        std::process::exit(1);
    }
}
