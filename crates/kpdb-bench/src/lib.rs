//! A deterministic synthetic Project generator and the core's performance
//! budgets. Used by `kpdb-bench` (the CI gate) and by tests.
//!
//! The default shape is the v1 scale target: 5,000 Tables with 10 Fields
//! each (50,000 Fields), in 50 top-level Groups, each holding 4 sub-Groups,
//! plus views, enums, triggers and sequences. Every Table has an identity
//! primary key; most Tables have a foreign key to a nearby earlier Table,
//! so the reference graph is realistic and the Project validates without
//! errors or warnings.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

/// Budgets, in milliseconds, for release builds. See `main.rs` for how
/// they were chosen.
pub const OPEN_BUDGET_MS: u128 = 2_000;
pub const APPLY_BUDGET_MS: u128 = 50;
/// Gate for commands that touch a whole Layout (a drag step, collapsing a
/// Group, moving one Object between Groups); see `main.rs`. Above the
/// product budget on purpose: a shared CI runner measured 50.3 ms for a
/// command that takes 14 ms on the laptop the product budget is judged on.
pub const LAYOUT_BUDGET_MS: u128 = 75;
/// Gate for bulk commands that move many Objects or Groups (20 Tables, or
/// the 125 Tables of a deleted Group), with or without a Layout; see
/// `main.rs`.
pub const BULK_LAYOUT_BUDGET_MS: u128 = 125;

#[derive(Debug, Clone, Copy)]
pub struct Shape {
    pub tables: usize,
    pub fields_per_table: usize,
    /// Top-level Groups; each has `SUBGROUPS` sub-Groups.
    pub groups: usize,
    pub split: bool,
    /// Also write `layouts/main.toml`, positioning every Group and Table.
    pub layout: bool,
}

pub const SUBGROUPS: usize = 4;

impl Shape {
    /// 5,000 Tables, 50,000 Fields.
    pub fn full(split: bool) -> Shape {
        Shape {
            tables: 5_000,
            fields_per_table: 10,
            groups: 50,
            split,
            layout: true,
        }
    }

    pub fn small(split: bool) -> Shape {
        Shape {
            tables: 60,
            fields_per_table: 6,
            groups: 3,
            split,
            layout: true,
        }
    }
}

/// The Id of Table `i`.
pub fn table_id(i: usize) -> String {
    format!("t{i:04}")
}

pub fn group_id(g: usize) -> String {
    format!("g{g:02}")
}

pub fn subgroup_id(g: usize, s: usize) -> String {
    format!("g{g:02}_s{s}")
}

/// A tiny deterministic generator (no `rand` dependency, stable forever).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

/// `(top group, sub group)` of Table `i`: Tables are spread evenly.
pub fn group_of(shape: &Shape, i: usize) -> (usize, usize) {
    let per_group = shape.tables.div_ceil(shape.groups);
    let g = i / per_group;
    let within = i % per_group;
    (g, within * SUBGROUPS / per_group)
}

fn table_toml(shape: &Shape, i: usize, rng: &mut Lcg, in_manifest: bool, out: &mut String) {
    let id = table_id(i);
    let (g, s) = group_of(shape, i);
    let _ = writeln!(out, "[tables.{id}]");
    if in_manifest {
        let _ = writeln!(out, "group = \"{}\"", subgroup_id(g, s));
    }
    let _ = writeln!(out, "db_name = \"Table{i}\"");
    let _ = writeln!(out, "display_name = \"Table {i}\"");
    let _ = writeln!(out, "comment = \"Synthetic table {i}.\"");
    let _ = writeln!(out, "primary_key = [\"id\"]\n");
    let _ = writeln!(
        out,
        "[tables.{id}.fields.id]\ntype = \"integer\"\nbits = 64\nidentity = true\n"
    );
    let types = [
        "string", "integer", "datetime", "boolean", "decimal", "uuid",
    ];
    let fk = i > 0 && !i.is_multiple_of(10);
    let mut fields = 1;
    if fk {
        let _ = writeln!(
            out,
            "[tables.{id}.fields.parent_id]\ntype = \"integer\"\nbits = 64\nnullable = true\n"
        );
        fields += 1;
    }
    let mut k = 0;
    while fields < shape.fields_per_table {
        let ty = types[rng.next() as usize % types.len()];
        let _ = write!(out, "[tables.{id}.fields.f{k}]\ntype = \"{ty}\"\n");
        match ty {
            "string" => out.push_str("length = 100\n"),
            "decimal" => out.push_str("precision = 12\nscale = 2\n"),
            _ => {}
        }
        if k % 3 == 0 {
            out.push_str("nullable = true\n");
        }
        if k % 4 == 0 {
            let _ = writeln!(out, "comment = \"Field {k} of table {i}.\"");
        }
        out.push('\n');
        fields += 1;
        k += 1;
    }
    if fk {
        // Reference one of the previous 50 Tables, so the graph is local.
        let back = 1 + (rng.next() as usize % 50.min(i));
        let _ = writeln!(
            out,
            "[tables.{id}.foreign_keys.fk_parent]\nfields = [\"parent_id\"]\nreferences = \"{}\"\nreferences_fields = [\"id\"]\non_delete = \"cascade\"\n",
            table_id(i - back)
        );
    }
    if i.is_multiple_of(5) && shape.fields_per_table > 3 {
        let _ = writeln!(out, "[tables.{id}.indexes.ix_f0]\nfields = [\"f0\"]\n");
    }
}

/// The non-Table Objects: enums, sequences, views and triggers. They stay
/// in the manifest (the Project root), in both forms.
fn other_objects(shape: &Shape, out: &mut String) {
    let n = (shape.tables / 100).max(1);
    for e in 0..n {
        let _ = writeln!(
            out,
            "[enums.status_{e}.values.open]\n[enums.status_{e}.values.closed]\n"
        );
        let _ = writeln!(out, "[sequences.seq_{e}]\nstart = 1\n");
    }
    for v in 0..n {
        let _ = writeln!(
            out,
            "[views.v{v:03}]\ndepends_on = [\"{}\", \"{}\"]\ndefinition = \"select 1\"\n",
            table_id(v * 7 % shape.tables),
            table_id((v * 13 + 1) % shape.tables)
        );
        let _ = writeln!(
            out,
            "[triggers.trg{v:03}]\ntable = \"{}\"\ntiming = \"after\"\nevents = [\"insert\"]\n",
            table_id(v * 11 % shape.tables)
        );
    }
}

/// A Layout that positions every Group and Table on a grid.
fn layout_toml(shape: &Shape) -> String {
    let mut out = String::from("format_version = 1\n\n");
    for g in 0..shape.groups {
        let _ = writeln!(
            out,
            "[entries.{}]\nparent = \"\"\nx = {}\ny = {}\n",
            group_id(g),
            (g % 10) * 4000,
            (g / 10) * 4000
        );
        for s in 0..SUBGROUPS {
            let _ = writeln!(
                out,
                "[entries.{}]\nparent = \"{}\"\nx = {}\ny = {}\n",
                subgroup_id(g, s),
                group_id(g),
                (s % 2) * 1800,
                (s / 2) * 1800
            );
        }
    }
    for i in 0..shape.tables {
        let (g, s) = group_of(shape, i);
        let _ = writeln!(
            out,
            "[entries.{}]\nparent = \"{}\"\nx = {}\ny = {}\n",
            table_id(i),
            subgroup_id(g, s),
            (i % 5) * 320,
            (i / 5 % 6) * 240
        );
    }
    out
}

/// Write the Project into `dir` (created if needed): a single `kpdb.toml`,
/// or split storage with one directory per Group.
pub fn generate(shape: &Shape, dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    if shape.layout {
        fs::create_dir_all(dir.join("layouts"))?;
        fs::write(dir.join("layouts").join("main.toml"), layout_toml(shape))?;
    }
    let mut rng = Lcg(0x5eed);
    let mut head = String::from("format_version = 1\nname = \"synthetic\"\n\n");
    if !shape.split {
        for g in 0..shape.groups {
            let _ = writeln!(
                head,
                "[groups.{}]\ndisplay_name = \"Group {g}\"\n",
                group_id(g)
            );
            for s in 0..SUBGROUPS {
                let _ = writeln!(
                    head,
                    "[groups.{}.groups.{}]\ndisplay_name = \"Sub {g}.{s}\"\n",
                    group_id(g),
                    subgroup_id(g, s)
                );
            }
        }
        for i in 0..shape.tables {
            table_toml(shape, i, &mut rng, true, &mut head);
        }
        other_objects(shape, &mut head);
        return fs::write(dir.join("kpdb.toml"), head);
    }
    // Split: one group.toml per sub-Group, holding that sub-Group's Tables.
    other_objects(shape, &mut head);
    fs::write(dir.join("kpdb.toml"), head)?;
    for g in 0..shape.groups {
        let gdir = dir.join(group_id(g));
        fs::create_dir_all(&gdir)?;
        fs::write(
            gdir.join("group.toml"),
            format!("display_name = \"Group {g}\"\n"),
        )?;
        for s in 0..SUBGROUPS {
            let sdir = gdir.join(subgroup_id(g, s));
            fs::create_dir_all(&sdir)?;
            let mut text = format!("display_name = \"Sub {g}.{s}\"\n\n");
            for i in (0..shape.tables).filter(|&i| group_of(shape, i) == (g, s)) {
                table_toml(shape, i, &mut rng, false, &mut text);
            }
            fs::write(sdir.join("group.toml"), text)?;
        }
    }
    Ok(())
}
