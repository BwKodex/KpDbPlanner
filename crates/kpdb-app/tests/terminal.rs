//! The PTY module, exercised for real: a shell is spawned, fed a command,
//! and its output read back. No display and no Tauri involved.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kpdb_app::terminal::{TerminalEvent, TerminalSpec, Terminals};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kpdb-term-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    // The shell may report a symlink-resolved path (macOS /var -> /private/var).
    let c = d.canonicalize().unwrap();
    // Windows canonicalize() adds a `\\?\` prefix the shell never shows.
    PathBuf::from(c.to_string_lossy().trim_start_matches(r"\\?\"))
}

/// A command that prints `KPDB_PROJECT`'s value and the working directory
/// between markers, in the platform's default shell syntax.
fn probe_command() -> &'static str {
    if cfg!(windows) {
        "echo PROJ=%KPDB_PROJECT%=END && echo CWD=%CD%=END\r\n"
    } else {
        "echo PROJ=$KPDB_PROJECT=END && echo CWD=$(pwd -P)=END\n"
    }
}

/// How long a test waits for the shell. Generous because a loaded machine can
/// be slow to start one; the polling loops return as soon as they see what
/// they wait for, so the happy path is not slowed.
const DEADLINE: Duration = Duration::from_secs(30);

/// A real terminal answers the shell's "where is the cursor?" query
/// (`ESC [ 6 n`) with `ESC [ row ; col R`. On Windows the console layer
/// (ConPTY) sends that query at start-up and waits for the answer before it
/// starts the shell, so a test host that never replies sees nothing but the
/// query. In the app, xterm.js replies; here the test does.
fn answer_cursor_query(terminals: &Terminals, id: u32, data: &str) {
    if data.contains("\x1b[6n") {
        let _ = terminals.write(id, b"\x1b[1;1R");
    }
}

/// Collect output until `needle` shows up or [`DEADLINE`] passes, answering
/// the cursor-position query on the way.
fn read_until(
    terminals: &Terminals,
    id: u32,
    rx: &Receiver<TerminalEvent>,
    needle: &str,
) -> String {
    let mut out = String::new();
    let deadline = Instant::now() + DEADLINE;
    while Instant::now() < deadline {
        if let Ok(TerminalEvent::Output { data, .. }) = rx.recv_timeout(Duration::from_millis(100))
        {
            answer_cursor_query(terminals, id, &data);
            out.push_str(&data);
            if out.contains(needle) {
                break;
            }
        }
    }
    out
}

fn spawn(spec: TerminalSpec) -> (Terminals, u32, Receiver<TerminalEvent>) {
    let (tx, rx) = channel();
    let tx = std::sync::Mutex::new(tx);
    let terminals = Terminals::new();
    let id = terminals
        .spawn(
            spec,
            Arc::new(move |e| {
                let _ = tx.lock().unwrap().send(e);
            }),
        )
        .expect("spawns a shell");
    (terminals, id, rx)
}

fn spec(cwd: &Path) -> TerminalSpec {
    TerminalSpec {
        cwd: cwd.to_path_buf(),
        env: vec![("KPDB_PROJECT".into(), cwd.to_string_lossy().into_owned())],
        shell: None,
        path_prepend: None,
        rows: 24,
        cols: 80,
    }
}

#[test]
fn the_shell_starts_in_the_project_root_with_the_project_in_its_environment() {
    let dir = tmp("cwd-env");
    let (terminals, id, rx) = spawn(spec(&dir));
    terminals.write(id, probe_command().as_bytes()).unwrap();
    let want = dir.to_string_lossy().into_owned();
    // The typed command is echoed back, but only the real output contains
    // the expanded values.
    let out = read_until(&terminals, id, &rx, &format!("CWD={want}=END"));
    assert!(
        out.contains(&format!("PROJ={want}=END")),
        "KPDB_PROJECT missing: {out:?}"
    );
    assert!(
        out.contains(&format!("CWD={want}=END")),
        "cwd is not the Project root: {out:?}"
    );
    terminals.close(id);
}

#[test]
fn a_command_in_the_prepended_directory_runs_by_name() {
    let dir = tmp("path");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let (name, body) = if cfg!(windows) {
        ("kpdb.cmd", "@echo off\r\necho FAKE-KPDB-RAN\r\n")
    } else {
        ("kpdb", "#!/bin/sh\necho FAKE-KPDB-RAN\n")
    };
    let exe = bin.join(name);
    std::fs::write(&exe, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut s = spec(&dir);
    s.path_prepend = Some(bin);
    // A plain sh, so no profile can reorder PATH in this test.
    if !cfg!(windows) {
        s.shell = Some("/bin/sh".into());
    }
    let (terminals, id, rx) = spawn(s);
    terminals.write(id, b"kpdb\r").unwrap();
    let out = read_until(&terminals, id, &rx, "FAKE-KPDB-RAN");
    assert!(out.contains("FAKE-KPDB-RAN"), "kpdb did not run: {out:?}");
    terminals.close(id);
}

#[test]
fn the_exit_of_the_shell_is_reported_with_its_status() {
    let dir = tmp("exit");
    let mut s = spec(&dir);
    if !cfg!(windows) {
        s.shell = Some("/bin/sh".into());
    }
    let (terminals, id, rx) = spawn(s);
    terminals.write(id, b"exit 3\r").unwrap();
    let deadline = Instant::now() + DEADLINE;
    let mut code = None;
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(TerminalEvent::Exit { id: got, code: c }) => {
                assert_eq!(got, id);
                code = Some(c);
                break;
            }
            Ok(TerminalEvent::Output { data, .. }) => answer_cursor_query(&terminals, id, &data),
            Err(_) => {}
        }
    }
    assert_eq!(code, Some(Some(3)), "exit event with status 3");
}

#[test]
fn several_terminals_are_independent_and_resizable() {
    let dir = tmp("tabs");
    let (terminals, a, _rx_a) = spawn(spec(&dir));
    let (tx, rx_b) = channel();
    let tx = std::sync::Mutex::new(tx);
    let b = terminals
        .spawn(
            spec(&dir),
            Arc::new(move |e| {
                let _ = tx.lock().unwrap().send(e);
            }),
        )
        .unwrap();
    assert_ne!(a, b);
    terminals.resize(b, 40, 120).unwrap();
    terminals.close(a);
    assert!(terminals.write(a, b"x").is_err(), "a closed tab is gone");
    terminals.write(b, probe_command().as_bytes()).unwrap();
    let want = dir.to_string_lossy().into_owned();
    let out = read_until(&terminals, b, &rx_b, &format!("CWD={want}=END"));
    assert!(out.contains(&format!("CWD={want}=END")), "{out:?}");
    terminals.close(b);
}

#[test]
fn kpdb_is_found_next_to_the_app_executable_then_in_the_dev_fallback() {
    let root = tmp("find");
    let app = root.join("app");
    let dev = root.join("dev");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(&dev).unwrap();
    let name = if cfg!(windows) { "kpdb.exe" } else { "kpdb" };
    let exe = app.join("kpdb-app");
    assert_eq!(kpdb_app::terminal::find_kpdb_dir(&exe, Some(&dev)), None);
    std::fs::write(dev.join(name), "").unwrap();
    assert_eq!(
        kpdb_app::terminal::find_kpdb_dir(&exe, Some(&dev)),
        Some(dev.clone())
    );
    std::fs::write(app.join(name), "").unwrap();
    assert_eq!(
        kpdb_app::terminal::find_kpdb_dir(&exe, Some(&dev)),
        Some(app)
    );
}
