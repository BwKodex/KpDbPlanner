//! Writes a synthetic Project to open in the app:
//! `cargo run -p kpdb-app --example sample_project -- <dir> [small|full]`

use kpdb_bench::Shape;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args
        .next()
        .expect("usage: sample_project <dir> [small|full]");
    let shape = match args.next().as_deref() {
        Some("full") => Shape::full(false),
        _ => Shape::small(false),
    };
    std::fs::create_dir_all(&dir).unwrap();
    kpdb_bench::generate(&shape, std::path::Path::new(&dir)).unwrap();
    println!("wrote {} Tables to {dir}", shape.tables);
}
