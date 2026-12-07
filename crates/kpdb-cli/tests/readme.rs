//! The README check (issue #69, umbrella #71): the one automated seam for
//! the README and its assets. It checks external, user-visible properties
//! only, never wording or layout:
//!
//! * every relative link and image in `README.md` resolves (media files are
//!   reported separately, see below);
//! * every `kpdb` command and flag shown in the README exists in the real
//!   `kpdb --help` output;
//! * the demo Project validates;
//! * GIF and still sizes stay within the budget (checked for the files that
//!   exist);
//! * the README links every required media file, and `docs/media/README.md`
//!   lists them (the manifest);
//! * the required media files exist. This is a separate test on purpose: the
//!   assets are captured by hand (issue #68), so until then it is a distinct,
//!   clearly reported failure that CI can tolerate with
//!   `KPDB_README_ALLOW_MISSING_MEDIA=1` (it then prints what is missing and
//!   passes). Remove that variable from CI once the media is committed.
//!
//! The tests are `#[ignore]`d so `cargo test --workspace` stays quick on
//! every OS; the Linux CI job runs them with `--include-ignored`:
//!
//! ```text
//! cargo test -p kpdb-cli --test readme -- --include-ignored
//! ```

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Every asset the README links, in tour order. Keep in step with
/// `docs/media/README.md` (a test checks that).
const REQUIRED_MEDIA: &[&str] = &[
    "tour-1-scale.gif",
    "tour-2-groups.gif",
    "tour-3-editing.gif",
    "tour-4-arrange.gif",
    "tour-5-agents.gif",
    "tour-6-export-themes.gif",
    "hero-dark.png",
    "hero-light.png",
    "group-dark.png",
    "group-light.png",
    "inspector-dark.png",
    "inspector-light.png",
    "print-dark.png",
    "print-light.png",
    "toml-dark.png",
    "toml-light.png",
];

const MAX_GIF_BYTES: u64 = 5 * 1024 * 1024;
const MAX_MEDIA_BYTES: u64 = 25 * 1024 * 1024;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn readme() -> String {
    fs::read_to_string(root().join("README.md")).expect("read README.md")
}

fn kpdb(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kpdb"))
        .args(args)
        .output()
        .expect("run kpdb");
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

/// The README split into prose and fenced code blocks.
struct Parts {
    prose: Vec<String>,
    code: Vec<String>,
}

fn parts(text: &str) -> Parts {
    let mut p = Parts {
        prose: Vec::new(),
        code: Vec::new(),
    };
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        } else if in_code {
            p.code.push(line.to_string());
        } else {
            p.prose.push(line.to_string());
        }
    }
    assert!(!in_code, "unterminated code fence in README.md");
    p
}

/// Relative link targets: `](x)`, and `src=`/`srcset=`/`href=` attributes.
fn link_targets(prose: &[String]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for line in prose {
        for marker in ["](", "src=\"", "srcset=\"", "href=\""] {
            let mut rest = line.as_str();
            while let Some(at) = rest.find(marker) {
                rest = &rest[at + marker.len()..];
                let end = rest.find(['"', ')', ' ']).unwrap_or(rest.len());
                let target = &rest[..end];
                let local = !target.is_empty()
                    && !target.starts_with('#')
                    && !target.contains("://")
                    && !target.starts_with("mailto:");
                if local {
                    let path = target.split('#').next().unwrap_or(target);
                    found.insert(path.to_string());
                }
            }
        }
    }
    found
}

fn is_media(target: &str) -> bool {
    target.starts_with("docs/media/") && target != "docs/media/README.md"
}

#[test]
#[ignore = "README check: run by the Linux CI job"]
fn relative_links_resolve() {
    let text = readme();
    let p = parts(&text);
    let missing: Vec<String> = link_targets(&p.prose)
        .into_iter()
        .filter(|t| !is_media(t))
        .filter(|t| !root().join(t).exists())
        .collect();
    assert!(
        missing.is_empty(),
        "README.md links to files that do not exist: {missing:?}"
    );
}

/// Command names from the `Commands:` section of a `--help` text.
fn subcommands(help: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_section = false;
    for line in help.lines() {
        if line.starts_with("Commands:") {
            in_section = true;
        } else if in_section {
            if !line.starts_with("  ") {
                break;
            }
            if let Some(name) = line.split_whitespace().next() {
                if name != "help" {
                    names.push(name.to_string());
                }
            }
        }
    }
    names
}

/// All `kpdb ...` invocations in the README: lines in code blocks and inline
/// code spans, cut at shell operators and comments.
fn invocations(p: &Parts) -> Vec<String> {
    let mut texts: Vec<String> = p.code.clone();
    for line in &p.prose {
        for (i, span) in line.split('`').enumerate() {
            if i % 2 == 1 {
                texts.push(span.to_string());
            }
        }
    }
    let mut out = Vec::new();
    for t in texts {
        let t = t.trim().trim_start_matches("$ ").trim();
        if !t.starts_with("kpdb ") {
            continue;
        }
        let cut = t
            .find(" #")
            .into_iter()
            .chain(t.find(" | "))
            .chain(t.find(" > "))
            .chain(t.find(" && "))
            .min()
            .unwrap_or(t.len());
        out.push(t[..cut].to_string());
    }
    out
}

#[test]
#[ignore = "README check: run by the Linux CI job"]
fn kpdb_commands_and_flags_exist() {
    let text = readme();
    let calls = invocations(&parts(&text));
    assert!(!calls.is_empty(), "README.md shows no `kpdb` command");
    let mut problems = Vec::new();
    for call in &calls {
        let mut path: Vec<&str> = Vec::new();
        let (ok, mut help) = kpdb(&["--help"]);
        assert!(ok, "kpdb --help failed");
        let mut flags = Vec::new();
        for tok in call.split_whitespace().skip(1) {
            if tok.starts_with('-') {
                flags.push(tok.split('=').next().unwrap().to_string());
            } else if flags.is_empty() && !subcommands(&help).is_empty() {
                if !subcommands(&help).iter().any(|c| c == tok) {
                    problems.push(format!("`{call}`: no such command `{tok}`"));
                    break;
                }
                path.push(tok);
                let mut args = path.clone();
                args.push("--help");
                let (ok, h) = kpdb(&args);
                assert!(ok, "kpdb {} --help failed", path.join(" "));
                help = h;
            }
        }
        for flag in flags {
            let word = |h: &str| {
                h.split(|c: char| !(c.is_alphanumeric() || c == '-'))
                    .any(|w| w == flag)
            };
            if !word(&help) {
                problems.push(format!("`{call}`: `kpdb {}` has no {flag}", path.join(" ")));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "README.md shows kpdb commands that `kpdb --help` does not know:\n{}",
        problems.join("\n")
    );
}

#[test]
#[ignore = "README check: run by the Linux CI job"]
fn demo_project_validates() {
    let demo = root().join("examples/shop-project");
    let (ok, out) = kpdb(&["validate", "-p", demo.to_str().unwrap()]);
    assert!(ok, "examples/shop-project does not validate:\n{out}");
}

#[test]
#[ignore = "README check: run by the Linux CI job"]
fn readme_links_every_required_media_file() {
    let text = readme();
    let p = parts(&text);
    let linked = link_targets(&p.prose);
    let manifest = fs::read_to_string(root().join("docs/media/README.md"))
        .expect("docs/media/README.md (the media manifest) must exist");
    let mut problems = Vec::new();
    for name in REQUIRED_MEDIA {
        if !linked.contains(&format!("docs/media/{name}")) {
            problems.push(format!("README.md does not link docs/media/{name}"));
        }
        if !manifest.contains(name) {
            problems.push(format!("docs/media/README.md does not list {name}"));
        }
    }
    for t in linked.iter().filter(|t| is_media(t)) {
        let name = t.trim_start_matches("docs/media/");
        if !REQUIRED_MEDIA.contains(&name) {
            problems.push(format!("README.md links {t}, which is not in the manifest"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
#[ignore = "README check: run by the Linux CI job"]
fn media_stays_within_size_budget() {
    let dir = root().join("docs/media");
    let mut total = 0;
    let mut problems = Vec::new();
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let size = entry.metadata().expect("metadata").len();
        total += size;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".gif") && size > MAX_GIF_BYTES {
            problems.push(format!("{name} is {size} bytes (budget {MAX_GIF_BYTES})"));
        }
    }
    if total > MAX_MEDIA_BYTES {
        problems.push(format!(
            "docs/media is {total} bytes (budget {MAX_MEDIA_BYTES})"
        ));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Separate from every other check: missing assets are the known gap until
/// issue #68 (hand capture) lands. With `KPDB_README_ALLOW_MISSING_MEDIA=1`
/// the gap is printed and tolerated; without it the test fails.
#[test]
#[ignore = "README check: run by the Linux CI job"]
fn required_media_files_exist() {
    let dir = root().join("docs/media");
    let missing: Vec<&str> = REQUIRED_MEDIA
        .iter()
        .copied()
        .filter(|n| !dir.join(n).is_file())
        .collect();
    if missing.is_empty() {
        return;
    }
    let report = format!(
        "MISSING MEDIA: {} of {} files absent from docs/media (capture is issue #68): {}",
        missing.len(),
        REQUIRED_MEDIA.len(),
        missing.join(", ")
    );
    if std::env::var("KPDB_README_ALLOW_MISSING_MEDIA").as_deref() == Ok("1") {
        eprintln!("{report}\n(tolerated: KPDB_README_ALLOW_MISSING_MEDIA=1)");
    } else {
        panic!("{report}");
    }
}
