//! Finding the model files of a Django project folder. Only reads files.

use std::fs;
use std::io;
use std::path::Path;

use crate::PyFile;

/// Folders that never hold the project's own models.
const SKIPPED_DIRS: [&str; 7] = [
    "migrations",
    "venv",
    "env",
    "node_modules",
    "site-packages",
    "__pycache__",
    "build",
];

fn skipped(name: &str) -> bool {
    name.starts_with('.') || SKIPPED_DIRS.contains(&name)
}

/// Every `models.py`, and every `.py` inside a `models/` package, below
/// `root` (or `root` itself when it is a file), in path order. Paths are
/// relative to `root`, with `/` separators.
pub fn collect_py_files(root: &Path) -> io::Result<Vec<PyFile>> {
    let mut out = Vec::new();
    if root.is_file() {
        let name = root
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        out.push(PyFile {
            path: name,
            text: fs::read_to_string(root)?,
        });
        return Ok(out);
    }
    fn walk(dir: &Path, root: &Path, in_models: bool, out: &mut Vec<PyFile>) -> io::Result<()> {
        let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if !skipped(&name) {
                    walk(&p, root, in_models || name == "models", out)?;
                }
            } else if name.ends_with(".py") && (name == "models.py" || in_models) {
                let rel = p
                    .strip_prefix(root)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push(PyFile {
                    path: rel,
                    text: fs::read_to_string(&p)?,
                });
            }
        }
        Ok(())
    }
    walk(root, root, false, &mut out)?;
    Ok(out)
}
