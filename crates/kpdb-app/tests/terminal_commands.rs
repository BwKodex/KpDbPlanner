//! The terminal, presets and file-watching commands as the IPC handlers use
//! them (kept apart from commands.rs to keep parallel tickets' edits apart).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kpdb_app::settings::Settings;
use kpdb_app::terminal::TerminalEvent;
use kpdb_app::watcher::WatchEvent;
use kpdb_app::{AppCore, TerminalPreset};
use kpdb_bench::Shape;

fn fixture(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kpdb-appterm-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    kpdb_bench::generate(&Shape::small(false), &dir).unwrap();
    dir
}

fn settings_path(name: &str) -> PathBuf {
    std::env::temp_dir()
        .join(format!(
            "kpdb-appterm-settings-{name}-{}",
            std::process::id()
        ))
        .join("settings.json")
}

fn app(name: &str) -> (AppCore, PathBuf, PathBuf) {
    let sp = settings_path(name);
    let _ = std::fs::remove_dir_all(sp.parent().unwrap());
    let app = AppCore::with_settings(Settings::open(&sp));
    (app, fixture(name), sp)
}

fn channel_sink<T: Send + 'static>() -> (Arc<dyn Fn(T) + Send + Sync>, Receiver<T>) {
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    (
        Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        }),
        rx,
    )
}

#[test]
fn a_terminal_needs_an_open_project_and_then_starts_in_its_root() {
    let (app, dir, _) = app("open");
    let (sink, rx) = channel_sink::<TerminalEvent>();
    let err = app.open_terminal(24, 80, sink.clone()).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1500");

    let summary = app.open_project(Path::new(&dir)).unwrap();
    let info = app.open_terminal(24, 80, sink).unwrap();
    assert_eq!(info.cwd, summary.path);
    let probe = if cfg!(windows) {
        "echo ROOT=%KPDB_PROJECT%=END\r"
    } else {
        "echo ROOT=$KPDB_PROJECT=END\n"
    };
    app.terminal_write(info.id, probe).unwrap();
    let want = format!("ROOT={}=END", summary.path);
    let mut out = String::new();
    let end = Instant::now() + Duration::from_secs(30);
    while Instant::now() < end && !out.contains(&want) {
        if let Ok(TerminalEvent::Output { data, .. }) = rx.recv_timeout(Duration::from_millis(100))
        {
            // Windows' console layer asks "where is the cursor?" (ESC [ 6 n)
            // and waits for the reply before starting the shell; xterm.js
            // answers in the app, so the test does the same.
            if data.contains("\x1b[6n") {
                let _ = app.terminal_write(info.id, "\x1b[1;1R");
            }
            out.push_str(&data);
        }
    }
    assert!(out.contains(&want), "output was {out:?}");
    app.terminal_close(info.id);
    assert_eq!(
        app.terminal_write(info.id, "x").unwrap_err().diagnostics[0].code,
        "KP1551"
    );
}

#[test]
fn presets_are_saved_in_app_settings_and_never_in_the_project() {
    let (app, dir, sp) = app("presets");
    app.open_project(Path::new(&dir)).unwrap();
    assert!(app.terminal_presets().unwrap().is_empty());
    let p = TerminalPreset {
        name: "Agent".into(),
        command: "claude".into(),
    };
    app.save_terminal_preset(p.clone()).unwrap();
    // Saving the same name replaces it.
    let p2 = TerminalPreset {
        command: "codex".into(),
        ..p
    };
    app.save_terminal_preset(p2.clone()).unwrap();
    assert_eq!(app.terminal_presets().unwrap(), vec![p2.clone()]);

    // A new app on the same settings file still has it...
    let again = AppCore::with_settings(Settings::open(&sp));
    assert_eq!(again.terminal_presets().unwrap(), vec![p2]);
    // ...and no Project file mentions it.
    let mut stack = vec![dir.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(text) = std::fs::read_to_string(&path) {
                assert!(!text.contains("codex"), "preset leaked into {path:?}");
            }
        }
    }
    app.delete_terminal_preset("Agent").unwrap();
    assert!(app.terminal_presets().unwrap().is_empty());

    let err = app
        .save_terminal_preset(TerminalPreset {
            name: " ".into(),
            command: "x".into(),
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1553");
}

#[test]
fn an_external_edit_is_seen_by_the_watcher_and_reloads_a_clean_project() {
    let (app, dir, _) = app("watch");
    app.open_project(Path::new(&dir)).unwrap();
    let (sink, rx) = channel_sink::<WatchEvent>();
    app.watch_project(sink).unwrap();
    std::thread::sleep(Duration::from_millis(300));

    // No change yet: nothing to do.
    let none = app.handle_disk_change().unwrap();
    assert!(none.files.is_empty() && !none.reloaded && none.event.is_none());

    // "A program in the terminal" renames a Table's display name on disk.
    let manifest = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "toml"))
        .expect("a manifest");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, format!("{text}\n# edited by an agent\n")).unwrap();
    let mut seen = false;
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end && !seen {
        seen = matches!(
            rx.recv_timeout(Duration::from_millis(100)),
            Ok(WatchEvent::Changed(_))
        );
    }
    assert!(seen, "the watcher reported the edit");

    let change = app.handle_disk_change().unwrap();
    assert!(!change.files.is_empty());
    assert!(change.reloaded, "a clean Project reloads");
    let ev = change.event.expect("a reset event for the UI");
    assert!(ev.reset);
    // Handled: asking again finds nothing new.
    assert!(app.handle_disk_change().unwrap().files.is_empty());
}

#[test]
fn an_external_edit_never_discards_unsaved_work() {
    let (app, dir, _) = app("dirty");
    app.open_project(Path::new(&dir)).unwrap();
    app.move_node("t0000", 300, 300, false).unwrap();
    let manifest = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "toml"))
        .unwrap();
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, format!("{text}\n# edited\n")).unwrap();
    let change = app.handle_disk_change().unwrap();
    assert!(!change.files.is_empty());
    assert!(!change.reloaded, "unsaved edits are kept");
    assert!(app.summary().unwrap().status.dirty);
}
