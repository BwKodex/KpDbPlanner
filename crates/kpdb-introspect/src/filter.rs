//! Include and exclude patterns, same rules as the manifest's Source
//! filters: a pattern with a `.` matches `schema.name`, one without matches
//! the name in any schema; `*` and `?` are wildcards; case-insensitive;
//! exclude wins.

use kpdb_core::import::model::QualName;
use kpdb_core::plan::import::glob_matches;

#[derive(Debug, Clone, Default)]
pub struct Filter {
    include: Vec<String>,
    exclude: Vec<String>,
}

impl Filter {
    pub fn new(include: &[String], exclude: &[String]) -> Self {
        Filter {
            include: include.to_vec(),
            exclude: exclude.to_vec(),
        }
    }

    pub fn passes(&self, name: &QualName) -> bool {
        let hit = |p: &String| {
            if p.contains('.') {
                glob_matches(p, &name.display())
            } else {
                glob_matches(p, &name.name)
            }
        };
        (self.include.is_empty() || self.include.iter().any(hit)) && !self.exclude.iter().any(hit)
    }
}
