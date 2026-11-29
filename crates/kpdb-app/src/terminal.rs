//! The integrated terminal's back end: pseudo-terminals (ConPTY on Windows,
//! openpty elsewhere, through `portable-pty`) running the user's shell.
//!
//! This module knows nothing about Tauri or the Project: it spawns a shell
//! in a directory with an environment, forwards bytes in, and calls a
//! [`TerminalSink`] with output and exit events. [`AppCore`](crate::AppCore)
//! decides the directory (the Project root) and the environment
//! (`KPDB_PROJECT`, `kpdb` on `PATH`); the shell forwards the sink's events to
//! the webview. That keeps it testable with a real shell and no display.
//!
//! Output is delivered as text. Bytes are decoded as UTF-8, with an
//! incomplete trailing sequence held back until the next read, and invalid
//! bytes replaced; terminals that need other encodings are out of scope.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};

/// What a terminal tells its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalEvent {
    /// Text the shell printed.
    Output { id: u32, data: String },
    /// The shell ended. `code` is its exit status when known.
    Exit { id: u32, code: Option<u32> },
}

/// Receives events from a terminal's reader threads.
pub type TerminalSink = Arc<dyn Fn(TerminalEvent) + Send + Sync>;

/// How to start one terminal.
#[derive(Debug, Clone)]
pub struct TerminalSpec {
    /// The working directory (the Project root).
    pub cwd: PathBuf,
    /// Extra environment variables, e.g. `KPDB_PROJECT`.
    pub env: Vec<(String, String)>,
    /// The program to run; `None` is [`default_shell`].
    pub shell: Option<String>,
    /// A directory to put first on `PATH` (where the `kpdb` binary lives).
    pub path_prepend: Option<PathBuf>,
    pub rows: u16,
    pub cols: u16,
}

struct Handle {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

/// The open terminals (tabs), by id.
pub struct Terminals {
    next: AtomicU32,
    open: Mutex<HashMap<u32, Handle>>,
}

impl Default for Terminals {
    fn default() -> Self {
        Self::new()
    }
}

/// The user's shell: `$SHELL`, else `/bin/sh`; on Windows `%COMSPEC%`
/// (cmd.exe), else `cmd.exe`.
pub fn default_shell() -> String {
    if cfg!(windows) {
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into())
    } else {
        std::env::var("SHELL")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/bin/sh".into())
    }
}

fn kpdb_binary() -> &'static str {
    if cfg!(windows) {
        "kpdb.exe"
    } else {
        "kpdb"
    }
}

/// Where the `kpdb` CLI lives, so the terminal can put it on `PATH`.
///
/// Looked up in order: next to the app executable (how a bundled or
/// `cargo install`ed app ships it), then the parent directory (the test and
/// example binaries sit in `target/<profile>/deps` or `examples`, one level
/// below `kpdb`), then `dev_fallback` (a source checkout's `target/debug`).
/// `None` when it is nowhere: the terminal still opens, without `kpdb`.
pub fn find_kpdb_dir(exe: &Path, dev_fallback: Option<&Path>) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let candidates = [Some(dir), dir.parent(), dev_fallback];
    candidates
        .into_iter()
        .flatten()
        .find(|d| d.join(kpdb_binary()).is_file())
        .map(Path::to_path_buf)
}

/// [`find_kpdb_dir`] for the running app, with this source checkout's
/// `target/debug` as the development fallback.
pub fn current_kpdb_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug");
    find_kpdb_dir(&exe, Some(&dev))
}

/// `PATH` with `dir` first. Falls back to the unchanged value when `dir`
/// cannot be joined (it contains the separator).
pub fn path_with(dir: &Path, existing: Option<OsString>) -> OsString {
    let mut parts = vec![dir.to_path_buf()];
    if let Some(e) = &existing {
        parts.extend(std::env::split_paths(e));
    }
    std::env::join_paths(parts).unwrap_or_else(|_| existing.unwrap_or_default())
}

/// Decode a byte stream as UTF-8 chunk by chunk, holding back a sequence cut
/// off at a chunk boundary.
#[derive(Default)]
struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut out = String::new();
        let mut rest: &[u8] = &self.pending;
        loop {
            match std::str::from_utf8(rest) {
                Ok(s) => {
                    out.push_str(s);
                    rest = &[];
                    break;
                }
                Err(e) => {
                    let (good, bad) = rest.split_at(e.valid_up_to());
                    out.push_str(std::str::from_utf8(good).unwrap_or_default());
                    match e.error_len() {
                        Some(n) => {
                            out.push('\u{FFFD}');
                            rest = &bad[n..];
                        }
                        None => {
                            rest = bad; // incomplete at the end: wait for more
                            break;
                        }
                    }
                }
            }
        }
        self.pending = rest.to_vec();
        out
    }
}

impl Terminals {
    pub fn new() -> Terminals {
        Terminals {
            next: AtomicU32::new(1),
            open: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u32, Handle>> {
        self.open.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Start a shell. Its output and exit go to `sink` from background
    /// threads. Returns the terminal's id.
    pub fn spawn(&self, spec: TerminalSpec, sink: TerminalSink) -> std::io::Result<u32> {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: spec.rows.max(1),
                cols: spec.cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(std::io::Error::other)?;
        let shell = spec.shell.clone().unwrap_or_else(default_shell);
        let mut cmd = CommandBuilder::new(&shell);
        // A GUI app on macOS inherits a minimal PATH; a login shell reads
        // the user's profile like Terminal.app does.
        if cfg!(target_os = "macos") {
            cmd.arg("-l");
        }
        cmd.cwd(&spec.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }
        if let Some(dir) = &spec.path_prepend {
            cmd.env("PATH", path_with(dir, std::env::var_os("PATH")));
        }
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(std::io::Error::other)?;
        // The child holds the slave; ours must close or the reader never
        // sees the end of the stream on Unix.
        drop(pair.slave);
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(std::io::Error::other)?;
        let writer = pair.master.take_writer().map_err(std::io::Error::other)?;
        let killer = child.clone_killer();
        let id = self.next.fetch_add(1, Ordering::SeqCst);

        let (drained_tx, drained_rx) = channel::<()>();
        let out_sink = sink.clone();
        std::thread::spawn(move || {
            let mut decoder = Utf8Stream::default();
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let data = decoder.push(&buf[..n]);
                if !data.is_empty() {
                    out_sink(TerminalEvent::Output { id, data });
                }
            }
            let _ = drained_tx.send(());
        });
        // Windows' ConPTY keeps the output pipe open after the shell ends, so
        // the exit is reported by waiting on the process, after giving the
        // reader a moment to deliver what is already buffered.
        std::thread::spawn(move || {
            let code = child.wait().ok().map(|s| s.exit_code());
            if let Err(RecvTimeoutError::Timeout) =
                drained_rx.recv_timeout(Duration::from_millis(300))
            {
                // reader still blocked: report anyway
            }
            sink(TerminalEvent::Exit { id, code });
        });

        self.lock().insert(
            id,
            Handle {
                master: pair.master,
                writer,
                killer,
            },
        );
        Ok(id)
    }

    fn with<T>(
        &self,
        id: u32,
        f: impl FnOnce(&mut Handle) -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        match self.lock().get_mut(&id) {
            Some(h) => f(h),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("no terminal {id}"),
            )),
        }
    }

    /// Send keystrokes (or pasted text) to the shell.
    pub fn write(&self, id: u32, data: &[u8]) -> std::io::Result<()> {
        self.with(id, |h| {
            h.writer.write_all(data)?;
            h.writer.flush()
        })
    }

    pub fn resize(&self, id: u32, rows: u16, cols: u16) -> std::io::Result<()> {
        self.with(id, |h| {
            h.master
                .resize(PtySize {
                    rows: rows.max(1),
                    cols: cols.max(1),
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(std::io::Error::other)
        })
    }

    /// End the shell (if still running) and forget the terminal. Unknown
    /// ids are ignored.
    pub fn close(&self, id: u32) {
        if let Some(mut h) = self.lock().remove(&id) {
            let _ = h.killer.kill();
        }
    }

    /// Close every terminal (the app is quitting or a Project closed).
    pub fn close_all(&self) {
        let ids: Vec<u32> = self.lock().keys().copied().collect();
        for id in ids {
            self.close(id);
        }
    }
}

impl Drop for Terminals {
    fn drop(&mut self) {
        self.close_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_multibyte_character_split_across_reads_is_decoded_whole() {
        let mut d = Utf8Stream::default();
        let euro = "€".as_bytes(); // 3 bytes
        assert_eq!(d.push(&euro[..2]), "");
        assert_eq!(d.push(&euro[2..]), "€");
    }

    #[test]
    fn invalid_bytes_become_a_replacement_character() {
        let mut d = Utf8Stream::default();
        assert_eq!(d.push(b"a\xffb"), "a\u{FFFD}b");
    }
}
