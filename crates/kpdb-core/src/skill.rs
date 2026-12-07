//! The Agent skill: saving it from the product into a repository
//! (`kpdb skill install`, and the app's "Save agent skill to Project...").
//!
//! The two skill files are embedded, so the CLI, the app and the repository
//! cannot drift apart. Each saved file starts with a marker line; an
//! untouched copy (marker intact) is updated on a re-run, a file without it
//! is the user's and is left alone unless `force` is given. Nothing here
//! edits the user's own instruction files: the instruction block is only
//! returned as text.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::diagnostic::Diagnostic;
use crate::eol;
use crate::lifecycle::lifecycle_diag;
use crate::project::MANIFEST_FILE;

/// Diagnostic codes for the Agent skill (KP0504-KP0506).
pub mod codes {
    /// The Project path does not hold a Project.
    pub const NOT_A_PROJECT: &str = "KP0504";
    /// A skill file or folder could not be read or written.
    pub const WRITE_FAILED: &str = "KP0505";
    /// Files were left alone because they lost their marker line (the app
    /// reports this as an error; the CLI as exit code 1).
    pub const REFUSED: &str = "KP0506";
}

/// The skill's folder name, below the skills folder.
pub const SKILL_NAME: &str = "kpdb-project";

/// The folder, relative to the repository root, that agents read skills from.
pub const DEFAULT_SKILLS_FOLDER: &str = ".agents/skills";

/// Marker inside the front matter of `SKILL.md` (a YAML comment, so the
/// front matter stays valid).
pub const SKILL_MARKER: &str =
    "# kpdb-agent-skill: saved by `kpdb skill install`, updated by running it again; delete this line to keep your own edits";

/// Marker at the top of the other files.
pub const FILE_MARKER: &str =
    "<!-- kpdb-agent-skill: saved by `kpdb skill install`, updated by running it again; delete this line to keep your own edits -->";

/// (file name, marker, embedded text with a `{marker}` line).
const FILES: [(&str, &str, &str); 2] = [
    ("SKILL.md", SKILL_MARKER, include_str!("skill/SKILL.md")),
    (
        "reference.md",
        FILE_MARKER,
        include_str!("skill/reference.md"),
    ),
];

#[derive(Debug, Default, Clone)]
pub struct InstallOptions {
    /// The skills folder to save into (the skill gets a subfolder there).
    /// Default: `.agents/skills` at the repository root.
    pub destination: Option<PathBuf>,
    /// Overwrite files that lost their marker.
    pub force: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOutcome {
    Written,
    Updated,
    Unchanged,
    Refused,
    /// Would have been written, but another file was refused so the skill
    /// is left as it was.
    Skipped,
}

impl FileOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            FileOutcome::Written => "written",
            FileOutcome::Updated => "updated",
            FileOutcome::Unchanged => "unchanged",
            FileOutcome::Refused => "refused",
            FileOutcome::Skipped => "skipped",
        }
    }
}

#[derive(Debug, Clone)]
pub struct FileReport {
    pub path: PathBuf,
    pub outcome: FileOutcome,
}

#[derive(Debug, Clone)]
pub struct InstallReport {
    /// The folder the skill files are in.
    pub skill_dir: PathBuf,
    pub files: Vec<FileReport>,
    /// Text for the user's own instruction file; shown or copied, never saved.
    pub instruction_block: String,
}

impl InstallReport {
    /// Why files were refused, when any were.
    pub fn refused_message(&self) -> Option<String> {
        let refused: Vec<String> = self
            .files
            .iter()
            .filter(|f| f.outcome == FileOutcome::Refused)
            .map(|f| f.path.display().to_string())
            .collect();
        (!refused.is_empty()).then(|| {
            format!(
                "nothing was written: no kpdb marker line in {}, so treated as your own copy; \
                 run again with force to replace {}, or leave {} as {} (removing the marker \
                 line from a saved file keeps it out of future updates)",
                refused.join(", "),
                if refused.len() == 1 { "it" } else { "them" },
                if refused.len() == 1 { "it" } else { "them" },
                if refused.len() == 1 {
                    "it is"
                } else {
                    "they are"
                },
            )
        })
    }
}

fn fail(what: &str, path: &Path, e: std::io::Error) -> Diagnostic {
    lifecycle_diag(
        codes::WRITE_FAILED,
        format!("{what} {}: {e}", path.display()),
    )
}

/// The text of a skill file as saved: the embedded text with its marker.
fn file_text(embedded: &str, marker: &str) -> String {
    embedded.replace("{marker}", marker)
}

/// Whether `text` still carries `marker` (first line, or the second inside
/// front matter).
fn has_marker(text: &str, marker: &str) -> bool {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.lines().take(2).any(|l| l.trim_end() == marker)
}

fn repo_root(project_dir: &Path) -> PathBuf {
    project_dir
        .ancestors()
        .find(|a| a.join(".git").exists())
        .unwrap_or(project_dir)
        .to_path_buf()
}

/// The skills folder `install` uses when none is chosen: `.agents/skills` at
/// the git root above the Project, else inside the Project folder.
pub fn default_destination(project: &Path) -> PathBuf {
    let dir = project_folder(project);
    let abs = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    repo_root(&abs).join(DEFAULT_SKILLS_FOLDER)
}

fn project_folder(project: &Path) -> &Path {
    if project.is_file() {
        project
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    } else {
        project
    }
}

fn slash_path(p: &Path) -> String {
    let parts: Vec<_> = p
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

fn instruction_block(project_rel: &str, skill_rel: &str) -> String {
    let guide = if project_rel == "." {
        crate::lifecycle::GUIDE_FILE.to_string()
    } else {
        format!("{project_rel}/{}", crate::lifecycle::GUIDE_FILE)
    };
    format!(
        "## Database schema (KpDbPlanner)\n\n\
         The database schema is a KpDbPlanner Project in `{project_rel}`. To change it, \
         follow the skill in `{skill_rel}/SKILL.md` and read `{guide}` first. \
         Edit the TOML files directly, then run `kpdb validate -p \"{project_rel}\"` \
         and fix what it reports.\n"
    )
}

/// Save the Agent skill for the Project at `project` (its folder or its
/// manifest). Returns what was written, updated, left unchanged or refused;
/// refused files are not an `Err`.
pub fn install(project: &Path, opts: &InstallOptions) -> Result<InstallReport, Diagnostic> {
    let project_dir = project_folder(project);
    if !project_dir.join(MANIFEST_FILE).is_file() {
        return Err(lifecycle_diag(
            codes::NOT_A_PROJECT,
            format!(
                "{} is not a Project (no {MANIFEST_FILE}); nothing was saved",
                project_dir.display()
            ),
        ));
    }
    let abs = std::path::absolute(project_dir).unwrap_or_else(|_| project_dir.to_path_buf());
    let root = repo_root(&abs);
    let skills = match &opts.destination {
        Some(d) => d.clone(),
        None => default_destination(project_dir),
    };
    let skill_dir = skills.join(SKILL_NAME);

    // decide everything before writing anything
    let mut plan = Vec::new();
    for (name, marker, embedded) in FILES {
        let path = skill_dir.join(name);
        let want = file_text(embedded, marker);
        let (outcome, text) = match fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (FileOutcome::Written, want),
            Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
                return Err(fail("cannot create folder for", &path, e))
            }
            Err(e) => return Err(fail("cannot read", &path, e)),
            Ok(bytes) => {
                let have = String::from_utf8_lossy(&bytes).into_owned();
                let owned = has_marker(&have, marker);
                if owned && eol::normalize(&have) == want {
                    (FileOutcome::Unchanged, want)
                } else if owned || opts.force {
                    (FileOutcome::Updated, eol::encode(&want, eol::detect(&have)))
                } else {
                    (FileOutcome::Refused, want)
                }
            }
        };
        plan.push((path, outcome, text));
    }
    // all or nothing: a refused file leaves the whole skill as it was
    if plan.iter().any(|(_, o, _)| *o == FileOutcome::Refused) {
        let files = plan
            .into_iter()
            .map(|(path, outcome, _)| FileReport {
                path,
                outcome: match outcome {
                    FileOutcome::Written | FileOutcome::Updated => FileOutcome::Skipped,
                    o => o,
                },
            })
            .collect();
        return Ok(finish(&root, &abs, skill_dir, files));
    }
    if plan
        .iter()
        .any(|(_, o, _)| matches!(o, FileOutcome::Written | FileOutcome::Updated))
    {
        fs::create_dir_all(&skill_dir).map_err(|e| fail("cannot create folder", &skill_dir, e))?;
    }
    let mut files = Vec::new();
    for (path, outcome, text) in plan {
        if matches!(outcome, FileOutcome::Written | FileOutcome::Updated) {
            fs::write(&path, text).map_err(|e| fail("cannot write", &path, e))?;
        }
        files.push(FileReport { path, outcome });
    }

    Ok(finish(&root, &abs, skill_dir, files))
}

fn finish(root: &Path, abs: &Path, skill_dir: PathBuf, files: Vec<FileReport>) -> InstallReport {
    let rel = |p: &Path| {
        p.strip_prefix(root)
            .map(slash_path)
            .unwrap_or_else(|_| p.display().to_string().replace('\\', "/"))
    };
    let skill_abs = std::path::absolute(&skill_dir).unwrap_or_else(|_| skill_dir.clone());
    InstallReport {
        instruction_block: instruction_block(&rel(abs), &rel(&skill_abs)),
        skill_dir,
        files,
    }
}
