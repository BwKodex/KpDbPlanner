//! Measures auto-arrange in the command layer on a generated Project:
//! `cargo run --release -p kpdb-app --example arrange_bench -- <project dir>`
//! (write one with the `sample_project` example, `full` for 5,000 Tables).
//!
//! While the arrangement runs on a worker thread, this thread keeps asking
//! for the scene and reports the slowest answer: that is how long the UI
//! would wait on the Session lock.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use kpdb_app::{AppCore, ArrangeRequest, ThemeName};

fn main() {
    let dir = std::env::args().nth(1).expect("usage: arrange_bench <dir>");
    let app = AppCore::new();
    let t = Instant::now();
    app.open_project(Path::new(&dir)).expect("opens");
    println!("open: {:?}", t.elapsed());
    let t = Instant::now();
    app.scene(ThemeName::Light).unwrap();
    println!("scene (baseline): {:?}", t.elapsed());
    let t = Instant::now();
    app.summary().unwrap();
    println!("summary (baseline, no arrange): {:?}", t.elapsed());

    for (label, keep) in [("whole Project", false), ("keep-existing", true)] {
        let done = AtomicBool::new(false);
        let last = std::sync::Mutex::new(None);
        let started = Instant::now();
        let (mut worst, mut calls) = (std::time::Duration::ZERO, 0u32);
        std::thread::scope(|sc| {
            let job = sc.spawn(|| {
                let out = app
                    .arrange(
                        &ArrangeRequest {
                            group: None,
                            keep_existing: keep,
                        },
                        &|p| *last.lock().unwrap() = Some(p),
                    )
                    .unwrap();
                done.store(true, Ordering::SeqCst);
                out
            });
            while !done.load(Ordering::SeqCst) {
                let t = Instant::now();
                app.summary().unwrap();
                worst = worst.max(t.elapsed());
                calls += 1;
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let out = job.join().unwrap();
            println!(
                "{label}: {:?} total, status {}, {} entries, last progress {:?}",
                started.elapsed(),
                out.status,
                out.entries,
                last.lock().unwrap()
            );
        });
        println!("  {calls} summary() calls while running, slowest {worst:?}");
        let t = Instant::now();
        app.undo().unwrap();
        println!("  undo: {:?}", t.elapsed());
    }
}
