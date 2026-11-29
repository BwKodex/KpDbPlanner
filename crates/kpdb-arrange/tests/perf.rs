//! Speed and cancellation at 5,000 Tables. Run in release mode (CI does):
//! `cargo test --release -p kpdb-arrange --test perf -- --ignored --nocapture`

mod shapes;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kpdb_arrange::*;
use shapes::*;

#[test]
#[ignore = "release-mode performance check"]
fn five_thousand_tables_within_three_seconds() {
    for (name, shape) in [
        ("nested", nested(7, 5000, 12)),
        ("flat", flat(11, 5000)),
        ("hub-heavy", hubby(13, 5000, 12)),
    ] {
        let t = Instant::now();
        let out = arrange(&shape.input).unwrap();
        let took = t.elapsed();
        let grid = grid_baseline(&shape.input, Params::default());
        let (ov, outside) = overlap_and_containment(&shape.input, &out);
        let area = total_area(&shape.input, &out) as f64 / total_area(&shape.input, &grid) as f64;
        let len = link_length(&shape.input, &out) / link_length(&shape.input, &grid);
        println!(
            "{name}: {} tables in {:.0} ms, overlaps={ov}, outside={outside}, area={:.1}% of grid, link length={:.1}% of grid",
            shape.tables.len(),
            took.as_secs_f64() * 1e3,
            area * 100.0,
            len * 100.0
        );
        assert!(took < Duration::from_secs(3), "{name}: {took:?}");
        assert_eq!((ov, outside), (0, 0), "{name}");
        assert!(area <= 1.25, "{name}: area {area}");
        assert!(
            len <= if name == "hub-heavy" { 0.80 } else { 0.70 },
            "{name}: link length {len}"
        );
    }
}

#[test]
#[ignore = "release-mode performance check"]
fn cancel_responds_within_a_second() {
    let shape = Arc::new(flat(11, 5000));
    let mut worst = Duration::ZERO;
    for delay_ms in [20u64, 100, 300, 800] {
        let cancel = Arc::new(AtomicBool::new(false));
        let (c2, s2) = (cancel.clone(), shape.clone());
        let handle = std::thread::spawn(move || {
            let hook = || c2.load(Ordering::Relaxed);
            let r = arrange_with(
                &s2.input,
                &mut Options {
                    cancel: Some(&hook),
                    ..Options::default()
                },
            );
            (r.is_err(), Instant::now())
        });
        std::thread::sleep(Duration::from_millis(delay_ms));
        let set_at = Instant::now();
        cancel.store(true, Ordering::Relaxed);
        let (cancelled, end) = handle.join().unwrap();
        if cancelled {
            let lat = end.duration_since(set_at);
            println!("cancel after {delay_ms} ms returned in {lat:?}");
            worst = worst.max(lat);
        } else {
            println!("cancel after {delay_ms} ms: arrange had already finished");
        }
    }
    assert!(
        worst < Duration::from_secs(1),
        "worst cancel latency {worst:?}"
    );
}
