//! `kpdb import` of an EF Source: static by default; the EF tools only with
//! `--run-ef-tools`, a warning and explicit confirmation.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

const MODEL: &str = r#"
#nullable enable
public class Customer { public int Id { get; set; } public string Name { get; set; } = null!; }
public class ShopContext : DbContext { public DbSet<Customer> Customers { get; set; } }
"#;

fn project() -> PathBuf {
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("kpdb-import-ef-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("kpdb.toml"),
        "format_version = 1\n\n[sources.shop]\nkind = \"ef\"\ndialect = \"postgresql\"\npath = \"src\"\n",
    )
    .unwrap();
    fs::write(dir.join("src/Model.cs"), MODEL).unwrap();
    dir
}

/// A stand-in for `dotnet`: records that it ran, writes SQL to `--output`.
#[cfg(unix)]
fn fake_dotnet(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("fake-dotnet.sh");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\ntouch '{}'\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"--output\" ]; then out=\"$2\"; fi; shift; done\nprintf 'CREATE TABLE people (id integer PRIMARY KEY, nick text);\\n' > \"$out\"\n",
            dir.join("ran").display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn run(dir: &Path, args: &[&str], stdin: &str, dotnet: Option<&Path>) -> (String, i32) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kpdb"));
    cmd.args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    if let Some(d) = dotnet {
        cmd.env("KPDB_DOTNET", d);
    }
    let mut child = cmd.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        out.status.code().unwrap(),
    )
}

#[test]
fn an_ef_source_imports_statically_by_default() {
    let dir = project();
    let (out, code) = run(&dir, &["import", "shop", "--yes"], "", None);
    assert_eq!(code, 0, "{out}");
    let toml = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    assert!(toml.contains("[tables.customers]"), "{toml}");
    assert!(dir.join("sync/shop.baseline.toml").exists());
}

#[cfg(unix)]
#[test]
fn the_tools_path_warns_and_runs_nothing_unless_confirmed() {
    let dir = project();
    let fake = fake_dotnet(&dir);
    // --yes applies the Plan; it does not confirm running project code
    let (out, code) = run(
        &dir,
        &["import", "shop", "--run-ef-tools", "--yes"],
        "n\n",
        Some(&fake),
    );
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("will build and run your project"), "{out}");
    assert!(!dir.join("ran").exists(), "the tools must not have run");
    // JSON mode cannot ask
    let (out, code) = run(
        &dir,
        &["import", "shop", "--run-ef-tools", "--json"],
        "",
        Some(&fake),
    );
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("KP1440"), "{out}");
    assert!(!dir.join("ran").exists());
}

#[cfg(unix)]
#[test]
fn confirming_runs_the_tools_and_imports_their_script() {
    let dir = project();
    let fake = fake_dotnet(&dir);
    let (out, code) = run(
        &dir,
        &[
            "import",
            "shop",
            "--run-ef-tools",
            "--confirm-run-project-code",
            "--yes",
        ],
        "",
        Some(&fake),
    );
    assert_eq!(code, 0, "{out}");
    assert!(dir.join("ran").exists());
    assert!(
        out.contains("KP1441"),
        "the warning is part of the report: {out}"
    );
    let toml = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    assert!(toml.contains("[tables.people]"), "{toml}");
    assert!(!toml.contains("[tables.customers]"), "{toml}");
}

#[test]
fn the_tools_flag_needs_an_ef_source() {
    let dir = project();
    fs::write(
        dir.join("kpdb.toml"),
        "format_version = 1\n\n[sources.shop]\nkind = \"ddl\"\ndialect = \"postgresql\"\npath = \"src\"\n",
    )
    .unwrap();
    let (out, code) = run(
        &dir,
        &[
            "import",
            "shop",
            "--run-ef-tools",
            "--confirm-run-project-code",
        ],
        "",
        None,
    );
    assert_eq!(code, 1, "{out}");
}
