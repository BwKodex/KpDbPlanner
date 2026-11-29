//! Times the canvas's core-side commands on a Project and writes the scene
//! as the JSON the frontend receives:
//! `cargo run --release -p kpdb-app --example scene_json -- <project dir> <scene.json>`

use std::time::Instant;

use kpdb_app::{AppCore, ThemeName};

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("usage: scene_json <project> <out.json>");
    let out = args.next().expect("usage: scene_json <project> <out.json>");
    let app = AppCore::new();
    let t = Instant::now();
    app.open_project(std::path::Path::new(&dir)).unwrap();
    println!("open_project        {:>8.1} ms", ms(t));
    let t = Instant::now();
    let summary = app.summary().unwrap();
    let summary_json = serde_json::to_string(&summary).unwrap();
    println!(
        "summary             {:>8.1} ms ({} objects, {:.2} MB JSON)",
        ms(t),
        summary.objects.len(),
        summary_json.len() as f64 / 1e6
    );
    let t = Instant::now();
    let id = &summary.objects[2500].id;
    let d = app.object_details(id).unwrap();
    println!(
        "object_details      {:>8.2} ms ({} bytes JSON)",
        ms(t),
        serde_json::to_string(&d).unwrap().len()
    );
    // the first call warms nothing persistent; report the median of 20
    let mut times = Vec::new();
    let mut scene = None;
    for _ in 0..20 {
        let t = Instant::now();
        scene = Some(app.scene(ThemeName::Light).unwrap());
        times.push(ms(t));
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let scene = scene.unwrap();
    let json = serde_json::to_string(&scene).unwrap();
    println!(
        "scene               {:>8.1} ms median ({} nodes, {} links, {:.1} MB JSON)",
        times[10],
        scene.nodes.len(),
        scene.links.len(),
        json.len() as f64 / 1e6
    );
    // the dark scene next to it, for comparing themes
    let dark = app.scene(ThemeName::Dark).unwrap();
    let dark_path = out.replace(".json", ".dark.json");
    std::fs::write(dark_path, serde_json::to_string(&dark).unwrap()).unwrap();
    let all: Vec<String> = scene.nodes.iter().map(|n| n.id.clone()).collect();
    let all_fields = app.table_fields(&all).unwrap();
    std::fs::write(
        out.replace(".json", ".fields.json"),
        serde_json::to_string(&all_fields).unwrap(),
    )
    .unwrap();
    let t = Instant::now();
    let ids: Vec<String> = scene
        .nodes
        .iter()
        .filter(|n| n.kind == "table")
        .take(60)
        .map(|n| n.id.clone())
        .collect();
    let rows = app.table_fields(&ids).unwrap();
    println!(
        "table_fields (60)   {:>8.1} ms ({} tables)",
        ms(t),
        rows.len()
    );
    let t = Instant::now();
    let n = scene.nodes.iter().find(|n| n.kind == "table").unwrap();
    app.move_node(&n.id, 8, 8, true).unwrap();
    println!("move_node           {:>8.1} ms", ms(t));
    let t = Instant::now();
    app.set_collapsed("g00", true).unwrap();
    println!("set_collapsed       {:>8.1} ms", ms(t));
    let t = Instant::now();
    app.set_hidden(&["g01"], true).unwrap();
    println!("set_hidden          {:>8.1} ms", ms(t));
    std::fs::write(&out, json).unwrap();
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}
