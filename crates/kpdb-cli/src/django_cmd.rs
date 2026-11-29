//! `kpdb export django`: generate models into `--out`, never touching
//! anything but the generated `<app>/models.py` files.

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use crate::{exit, open_clean, Common, EXIT_ERRORS, EXIT_OK};

pub fn run(out: &Path, common: &Common) -> ExitCode {
    let Some((project, _warnings)) = open_clean(common) else {
        return exit(EXIT_ERRORS);
    };
    let export = kpdb_core::export::django::generate(&project);
    let shown = out.to_string_lossy().replace('\\', "/");
    println!("Exported Django models to {shown}");
    for (rel, content) in &export.files {
        let path = out.join(rel);
        let current = fs::read_to_string(&path).ok();
        let status = if current.as_deref() == Some(content.as_str()) {
            "unchanged"
        } else {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir).expect("create output folder");
            }
            fs::write(&path, content).expect("write models.py");
            "wrote"
        };
        println!("  {status} {shown}/{rel}");
    }
    for d in &export.diagnostics {
        print!("{}", d.render());
    }
    exit(EXIT_OK)
}
