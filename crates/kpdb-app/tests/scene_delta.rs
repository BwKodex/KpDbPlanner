//! Delta scenes (ticket #53, ADR 0010): a frontend that applies each
//! `scene_update` to the scene it holds must always end up with exactly the
//! scene a full `scene` call returns. Driven like the IPC handlers, with
//! random edit sequences (a differential test against the full scene).

use std::path::{Path, PathBuf};

use kpdb_app::{AppCore, Scene, SceneUpdate, ThemeName};
use kpdb_bench::Shape;

fn open(name: &str, shape: &Shape) -> (AppCore, PathBuf) {
    let dir = std::env::temp_dir().join(format!("kpdb-delta-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    kpdb_bench::generate(shape, &dir).unwrap();
    let app = AppCore::new();
    app.open_project(Path::new(&dir)).expect("opens");
    (app, dir)
}

/// What the frontend's controller holds: the scene and the serial it has.
#[derive(Default)]
struct Client {
    scene: Option<Scene>,
    serial: Option<u32>,
    full: u32,
    delta: u32,
    delta_nodes: usize,
}

impl Client {
    /// One refresh, as the controller does it: ask with the serial held,
    /// apply what comes back.
    fn refresh(&mut self, app: &AppCore, theme: ThemeName, forget: bool) {
        if forget {
            self.serial = None;
        }
        let update = app.scene_update(theme, self.serial).unwrap();
        match &update {
            SceneUpdate::Full { .. } => self.full += 1,
            SceneUpdate::Delta { nodes, .. } => {
                self.delta += 1;
                self.delta_nodes += nodes.len();
            }
        }
        let (scene, serial) = update
            .apply_to(self.scene.take(), self.serial)
            .expect("an update the client can apply");
        self.scene = Some(scene);
        self.serial = Some(serial);
    }
}

/// A tiny deterministic generator (no `rand` dependency).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

fn same(a: &Scene, b: &Scene) -> bool {
    serde_json::to_value(a).unwrap() == serde_json::to_value(b).unwrap()
}

#[test]
fn applying_updates_always_gives_exactly_the_full_scene() {
    for (seed, shape) in [(1u64, Shape::small(false)), (2, Shape::small(true))] {
        let (app, _dir) = open(&format!("random{seed}"), &shape);
        let mut rng = Lcg(seed);
        let mut client = Client::default();
        let theme = ThemeName::Light;
        client.refresh(&app, theme, false);
        let full = app.scene(theme).unwrap();
        let tables: Vec<String> = full
            .nodes
            .iter()
            .filter(|n| n.kind == "table")
            .map(|n| n.id.clone())
            .collect();
        let groups: Vec<String> = full
            .nodes
            .iter()
            .filter(|n| n.kind == "group")
            .map(|n| n.id.clone())
            .collect();
        for step in 0..120 {
            let t = tables[rng.next(tables.len())].clone();
            let g = groups[rng.next(groups.len())].clone();
            let (dx, dy) = ((rng.next(40) * 8) as i64, (rng.next(40) * 8) as i64);
            // each op may be refused (a hidden id, say): the scene must still agree
            let _ = match rng.next(9) {
                0..=2 => app.move_node(&t, dx, dy, true).map(|_| ()),
                3 => app.move_node(&g, dx, dy, false).map(|_| ()),
                4 => app.set_collapsed(&g, rng.next(2) == 0).map(|_| ()),
                5 => app.set_hidden(&[g.as_str()], rng.next(3) == 0).map(|_| ()),
                6 => app.undo().map(|_| ()),
                7 => app.redo().map(|_| ()),
                _ => app.end_drag(),
            };
            // sometimes the client forgot what it had (a reset): it must get a full scene
            let forget = rng.next(10) == 0;
            let before = (client.full, client.delta);
            client.refresh(&app, theme, forget);
            if forget {
                assert_eq!(
                    client.full,
                    before.0 + 1,
                    "step {step}: no serial, full scene"
                );
            }
            assert!(
                same(client.scene.as_ref().unwrap(), &app.scene(theme).unwrap()),
                "step {step}: the client's scene differs from the full scene"
            );
        }
        assert!(
            client.delta > 10,
            "refreshes after a move are deltas ({} full, {} delta)",
            client.full,
            client.delta
        );
    }
}

#[test]
fn a_drag_step_sends_only_the_nodes_that_changed() {
    let (app, _dir) = open("drag", &Shape::small(false));
    let mut client = Client::default();
    client.refresh(&app, ThemeName::Light, false);
    let total = client.scene.as_ref().unwrap().nodes.len();
    app.move_node("t0000", 160, 96, true).unwrap();
    client.refresh(&app, ThemeName::Light, false);
    assert_eq!(client.delta, 1);
    // the Table, and its Groups whose derived size or tile may follow it
    assert!(
        client.delta_nodes >= 1 && client.delta_nodes < total / 2,
        "{} of {total} nodes sent",
        client.delta_nodes
    );
    // nothing changed: an empty delta
    let again = app.scene_update(ThemeName::Light, client.serial).unwrap();
    match again {
        SceneUpdate::Delta { nodes, .. } => assert!(nodes.is_empty()),
        SceneUpdate::Full { .. } => panic!("expected a delta"),
    }
}

#[test]
fn a_changed_theme_a_stale_serial_or_a_new_project_gets_a_full_scene() {
    let (app, dir) = open("fallback", &Shape::small(false));
    let mut client = Client::default();
    client.refresh(&app, ThemeName::Light, false);
    // another theme: every fill changes, and the cache holds the light scene
    let update = app.scene_update(ThemeName::Dark, client.serial).unwrap();
    assert!(matches!(update, SceneUpdate::Full { .. }));
    // the serial the client holds is now stale (the dark scene was sent since)
    let update = app.scene_update(ThemeName::Light, client.serial).unwrap();
    assert!(matches!(update, SceneUpdate::Full { .. }));
    // the update that does arrive applies to nothing when the client holds nothing
    let delta = SceneUpdate::Delta {
        base: 1,
        serial: 2,
        nodes: Vec::new(),
    };
    assert!(delta.apply_to(None, None).is_err());
    // after opening another Project the old serial is meaningless
    let held = match app.scene_update(ThemeName::Light, None).unwrap() {
        SceneUpdate::Full { serial, .. } => serial,
        _ => panic!("full expected"),
    };
    app.open_project(Path::new(&dir)).unwrap();
    let update = app.scene_update(ThemeName::Light, Some(held)).unwrap();
    assert!(matches!(update, SceneUpdate::Full { .. }));
}

#[test]
fn structural_changes_fall_back_to_a_full_scene() {
    let (app, _dir) = open("structural", &Shape::small(false));
    let mut client = Client::default();
    client.refresh(&app, ThemeName::Light, false);
    // hiding a Group removes nodes: the set of ids changes
    app.set_hidden(&["g00"], true).unwrap();
    let before = client.full;
    client.refresh(&app, ThemeName::Light, false);
    assert_eq!(client.full, before + 1);
    assert!(same(
        client.scene.as_ref().unwrap(),
        &app.scene(ThemeName::Light).unwrap()
    ));
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("frontend/src/fixtures/sceneUpdates.json")
}

/// The TypeScript `applyUpdate` (`frontend/src/sceneDelta.ts`) is checked
/// against updates the core really produced: this test writes them, the
/// Vitest test `sceneDelta.test.ts` replays them. Regenerate with
/// `KPDB_UPDATE_TYPES=1 cargo test -p kpdb-app --test scene_delta`.
#[test]
fn updates_for_the_typescript_applier_are_up_to_date() {
    let shape = Shape {
        tables: 12,
        fields_per_table: 2,
        groups: 2,
        split: false,
        layout: true,
    };
    let (app, _dir) = open("fixture", &shape);
    let theme = ThemeName::Light;
    let mut steps = Vec::new();
    let mut held: Option<(Scene, u32)> = None;
    let mut record = |name: &str, app: &AppCore, held: &mut Option<(Scene, u32)>| {
        let update = app.scene_update(theme, held.as_ref().map(|h| h.1)).unwrap();
        let applied = update
            .clone()
            .apply_to(
                held.as_ref().map(|h| h.0.clone()),
                held.as_ref().map(|h| h.1),
            )
            .unwrap();
        steps.push(serde_json::json!({
            "name": name,
            "held": held.as_ref().map(|h| &h.0),
            "heldSerial": held.as_ref().map(|h| h.1),
            "update": &update,
            "expected": &applied.0,
        }));
        *held = Some(applied);
    };
    record("first fetch is a full scene", &app, &mut held);
    app.move_node("t0000", 160, 96, true).unwrap();
    record("a Table drag step is a delta", &app, &mut held);
    app.move_node("g00", 400, 200, true).unwrap();
    record("a Group drag step is a delta", &app, &mut held);
    record("nothing changed is an empty delta", &app, &mut held);
    app.set_collapsed("g00", true).unwrap();
    record(
        "collapsing a Group falls back to a full scene",
        &app,
        &mut held,
    );
    let doc = serde_json::json!({ "steps": steps });
    let text = serde_json::to_string_pretty(&doc).unwrap() + "\n";
    if std::env::var_os("KPDB_UPDATE_TYPES").is_some() {
        std::fs::create_dir_all(fixture_path().parent().unwrap()).unwrap();
        std::fs::write(fixture_path(), &text).unwrap();
        return;
    }
    let on_disk = std::fs::read_to_string(fixture_path()).unwrap_or_default();
    assert_eq!(
        on_disk.replace("\r\n", "\n"),
        text,
        "frontend/src/fixtures/sceneUpdates.json is stale; run \
         `KPDB_UPDATE_TYPES=1 cargo test -p kpdb-app --test scene_delta` and commit"
    );
}
