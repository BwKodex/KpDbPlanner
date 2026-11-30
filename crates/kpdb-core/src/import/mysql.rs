//! MySQL DDL reader, also used for MariaDB (`sqlparser` has no MariaDB
//! dialect; its MySQL one reads the common ground, and what it cannot read
//! is reported per statement, never fatal). Types keep MySQL spellings in
//! the native option (`tinyint(1)`, `int unsigned`, collations, `ON UPDATE`).
//!
//! Known `sqlparser` gaps (statements that fail with KP1100 unless noted):
//!
//! * MariaDB-only table options: `TRANSACTIONAL=`, `PAGE_CHECKSUM=`,
//!   `PAGE_COMPRESSED=`; `WITH SYSTEM VERSIONING`; `PERIOD FOR` clauses.
//! * `PERSISTENT` generated columns; `NOCYCLE` in `CREATE SEQUENCE`;
//!   `DEFAULT NEXT VALUE FOR seq` (`nextval(seq)` reads).
//! * MariaDB-only column types: `UUID` maps to uuid, `INET6` reads as unknown.
//! * `CREATE TABLE ... PARTITION BY` is cut off before parsing and reported
//!   (KP1201 + KP1200), so the table itself imports.

use sqlparser::dialect::MySqlDialect;

use super::ddl::{self, type_parts, Bodies, Mapped, Pre, Spec, Stmt, Syntax};
use super::model::{SourceColumn, SourceDefault, SourceView};
use super::{ReadResult, SqlFile};

pub const DIALECT: &str = "mysql";
/// MariaDB is read with the same reader.
pub const MARIADB: &str = "mariadb";

pub fn read(files: &[SqlFile]) -> ReadResult {
    let spec = Spec {
        dialect: &MySqlDialect {},
        syntax: Syntax {
            hash_comment: true,
            backslash_escapes: true,
            backticks: true,
            delimiter_command: true,
            bodies: Bodies::None,
            ..Syntax::default()
        },
        default_schema: None,
        pre,
        map_type,
        harmless: &["REPLACE", "FLUSH", "HANDLER", "SAVEPOINT", "RELEASE"],
        integer_pk_is_identity: false,
    };
    ddl::read(&spec, files)
}

fn pre(s: &Stmt) -> Pre {
    let body = ddl::strip_leading_comments(&s.text);
    let upper = body.trim_start().to_uppercase();
    if let Some(db) = upper.strip_prefix("USE ") {
        let _ = db;
        let name = body.trim_start()[4..]
            .trim()
            .trim_matches(['`', '"', '\'', ';'])
            .to_string();
        return Pre::Use(name);
    }
    if upper.starts_with("CREATE TABLE") {
        if let Some((cut, tail)) = split_partitioning(&s.text) {
            return Pre::Rewritten {
                sql: cut,
                notes: vec![
                    "sqlparser cannot read table partitioning; the clause was cut off so the table imports"
                        .to_string(),
                ],
                computed: Vec::new(),
                lost: vec![format!(
                    "partitioning (`{}`)",
                    tail.split_whitespace().take(3).collect::<Vec<_>>().join(" ")
                )],
            };
        }
    }
    Pre::Parse(s.text.clone())
}

/// Cut a trailing `PARTITION BY ...` (at bracket depth 0, outside strings)
/// off a CREATE TABLE.
fn split_partitioning(text: &str) -> Option<(String, String)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (n, &(i, c)) in chars.iter().enumerate() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' && q != '`' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' | '`' => quote = Some(c),
            '(' => depth += 1,
            ')' => depth -= 1,
            _ if depth == 0
                && (c == 'P' || c == 'p')
                && (n == 0 || chars[n - 1].1.is_whitespace())
                && text[i..].to_uppercase().starts_with("PARTITION BY") =>
            {
                return Some((
                    text[..i].trim_end().to_string(),
                    text[i..].trim().to_string(),
                ));
            }
            _ => {}
        }
    }
    None
}

fn map_type(text: &str) -> Mapped {
    let (base, args, _) = type_parts(text);
    let unsigned = base.ends_with(" unsigned") || base.ends_with(" unsigned zerofill");
    let base_name = base
        .trim_end_matches(" zerofill")
        .trim_end_matches(" unsigned")
        .trim()
        .to_string();
    let verbatim = text.to_lowercase();
    let native_if_unsigned = |m: Mapped| -> Mapped {
        if unsigned {
            Mapped {
                native: Some(verbatim.clone()),
                ..m
            }
        } else {
            m
        }
    };
    let int = |bits: u32| {
        native_if_unsigned(Mapped {
            bits: Some(bits),
            ..Mapped::of("integer")
        })
    };
    match base_name.as_str() {
        "bool" | "boolean" => Mapped::of("boolean"),
        "tinyint" if args.first() == Some(&1) && !unsigned => Mapped {
            native: Some("tinyint(1)".into()),
            ..Mapped::of("boolean")
        },
        "tinyint" => int(8),
        "smallint" => int(16),
        "mediumint" => Mapped {
            native: Some(verbatim.clone()),
            bits: Some(32),
            ..Mapped::of("integer")
        },
        "int" | "integer" => int(32),
        "bigint" => int(64),
        "serial" => Mapped {
            bits: Some(64),
            identity: true,
            native: Some("bigint unsigned".into()),
            ..Mapped::of("integer")
        },
        "decimal" | "numeric" | "dec" | "fixed" => native_if_unsigned(Mapped {
            precision: args.first().copied().or(Some(10)),
            scale: args.get(1).copied().or(Some(0)),
            ..Mapped::of("decimal")
        }),
        "float" => native_if_unsigned(Mapped {
            bits: Some(32),
            ..Mapped::of("float")
        }),
        "double" | "double precision" | "real" => native_if_unsigned(Mapped {
            bits: Some(64),
            ..Mapped::of("float")
        }),
        "varchar" | "nvarchar" | "national varchar" => Mapped {
            length: args.first().copied(),
            ..Mapped::of("string")
        },
        "char" | "nchar" | "national char" => Mapped {
            length: Some(args.first().copied().unwrap_or(1)),
            native: Some(verbatim.clone()),
            ..Mapped::of("string")
        },
        "tinytext" | "text" | "mediumtext" | "longtext" => Mapped {
            native: (base_name != "text").then(|| verbatim.clone()),
            ..Mapped::of("string")
        },
        "binary" | "varbinary" => Mapped {
            length: args.first().copied(),
            ..Mapped::of("binary")
        },
        "tinyblob" | "blob" | "mediumblob" | "longblob" => Mapped {
            native: (base_name != "blob").then(|| verbatim.clone()),
            ..Mapped::of("binary")
        },
        "date" => Mapped::of("date"),
        "time" => Mapped {
            timezone: Some(false),
            ..Mapped::of("time")
        },
        "datetime" => Mapped {
            timezone: Some(false),
            native: args.first().map(|_| verbatim.clone()),
            ..Mapped::of("datetime")
        },
        "timestamp" => Mapped {
            timezone: Some(true),
            native: Some(verbatim.clone()),
            ..Mapped::of("datetime")
        },
        "year" => Mapped {
            native: Some("year".into()),
            bits: Some(16),
            ..Mapped::of("integer")
        },
        "json" => Mapped::of("json"),
        // MariaDB 10.7+
        "uuid" => Mapped {
            native: Some("uuid".into()),
            ..Mapped::of("uuid")
        },
        "enum" => Mapped::of("enum"),
        _ => Mapped {
            native: Some(verbatim),
            unknown: true,
            ..Mapped::of("string")
        },
    }
}

/// What [`apply_native_type`] learned besides the Logical type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeMapping {
    /// The type is not modelled: the column is a string with the native type.
    pub unknown: bool,
}

/// For live readers (`kpdb-introspect`): map a type as the catalog prints
/// it (`COLUMN_TYPE`, e.g. `int unsigned`, `decimal(12,2)`) onto `col`, with
/// the same rules as the DDL reader so both give the same Project. MySQL and
/// MariaDB share one mapping.
pub fn apply_native_type(text: &str, col: &mut SourceColumn) -> TypeMapping {
    let m = map_type(text);
    m.apply(col);
    TypeMapping { unknown: m.unknown }
}

/// For live readers: a default (as SQL text) read with the DDL reader's
/// rules, shaped to the Logical type `ty` (`'1'` on a boolean is `true`).
pub fn default_from_text(text: &str, ty: &str) -> SourceDefault {
    ddl::default_from_text(&MySqlDialect {}, text, ty)
}

/// For live readers: a check expression rendered as the DDL reader does.
pub fn check_expression(text: &str) -> String {
    ddl::check_from_text(&MySqlDialect {}, text)
}

/// For live readers: a view from its stored `SELECT`, as the DDL reader
/// reads it. Names the view reads are as written (a catalog may qualify them
/// with the database).
pub fn view_from_text(sql: &str) -> Option<SourceView> {
    ddl::view_from_text(&MySqlDialect {}, sql, None)
}
