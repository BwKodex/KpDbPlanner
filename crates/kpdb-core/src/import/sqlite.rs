//! SQLite DDL reader, for `sqlite3 .schema` / `.dump` output and hand-written
//! scripts. SQLite stores no comments, so there are none to import. A
//! column's declared type is mapped by name first and by SQLite's affinity
//! rules second; the declared spelling stays in the native option where the
//! Logical type loses it (`bigint`, `datetime`, ...). `STRICT` and
//! `WITHOUT ROWID` are table options the model cannot hold and are listed
//! in the report, as are virtual tables, triggers, partial and expression
//! indexes.

use sqlparser::dialect::SQLiteDialect;

use super::ddl::{self, type_parts, Bodies, Mapped, Pre, Spec, Stmt, Syntax};
use super::{ReadResult, SqlFile};

pub const DIALECT: &str = "sqlite";

pub fn read(files: &[SqlFile]) -> ReadResult {
    let spec = Spec {
        dialect: &SQLiteDialect {},
        syntax: Syntax {
            brackets: true,
            backticks: true,
            bodies: Bodies::BeginEnd,
            ..Syntax::default()
        },
        default_schema: None,
        pre,
        map_type,
        harmless: &["REINDEX", "ATTACH", "DETACH", "SAVEPOINT", "RELEASE", "END"],
        integer_pk_is_identity: true,
    };
    ddl::read(&spec, files)
}

fn pre(s: &Stmt) -> Pre {
    // `sqlite3` shell dot-commands (`.schema`, `.mode`) are not SQL
    let text: String = s
        .text
        .lines()
        .skip_while(|l| l.trim_start().starts_with('.'))
        .collect::<Vec<_>>()
        .join("\n");
    let body = ddl::strip_leading_comments(&text);
    let upper = body.to_uppercase();
    let mut words = upper
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty());
    let (a, b) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    // sqlparser cannot read `PRAGMA name=OFF`; pragmas are not schema
    if matches!(
        a,
        "PRAGMA" | "BEGIN" | "COMMIT" | "END" | "ROLLBACK" | "VACUUM" | "ANALYZE"
    ) {
        return Pre::Skip;
    }
    if a == "CREATE" && b == "VIRTUAL" {
        let name = body
            .split_whitespace()
            .nth(3)
            .unwrap_or("")
            .trim_matches(['"', '`', '[', ']', '\'']);
        let module = upper
            .split_once(" USING ")
            .and_then(|(_, m)| m.split(|c: char| !c.is_alphanumeric() && c != '_').next())
            .unwrap_or("")
            .to_lowercase();
        return Pre::Unmodelled(format!("virtual table `{name}` ({module})"));
    }
    // SQLite's own bookkeeping tables
    if a == "CREATE" && upper.contains("SQLITE_") {
        let name_pos = upper.find("TABLE").map(|i| &upper[i + 5..]);
        if name_pos.is_some_and(|n| {
            n.trim_start()
                .trim_start_matches("IF NOT EXISTS")
                .trim_start()
                .starts_with("SQLITE_")
        }) {
            return Pre::Skip;
        }
    }
    Pre::Parse(text)
}

fn map_type(text: &str) -> Mapped {
    let (base, args, _) = type_parts(text);
    let declared = text.to_lowercase();
    let m = |ty: &'static str| Mapped::of(ty);
    let int = |bits: u32| Mapped {
        bits: Some(bits),
        native: Some(declared.clone()),
        ..m("integer")
    };
    match base.as_str() {
        "" => m("string"),
        "integer" => Mapped {
            bits: Some(64),
            ..m("integer")
        },
        "tinyint" | "int2" if base == "tinyint" => int(8),
        "smallint" | "int2" => int(16),
        "mediumint" | "int" => int(32),
        "bigint" | "int8" | "unsigned big int" => int(64),
        "boolean" | "bool" => m("boolean"),
        "text" | "clob" => m("string"),
        "varchar" | "nvarchar" | "character" | "varying character" | "native character"
        | "char" | "nchar" => Mapped {
            length: args.first().copied(),
            ..m("string")
        },
        "blob" => m("binary"),
        "real" | "double" | "double precision" | "float" => Mapped {
            bits: Some(64),
            native: (base == "float").then(|| declared.clone()),
            ..m("float")
        },
        "numeric" | "decimal" => Mapped {
            precision: args.first().copied(),
            scale: args.get(1).copied(),
            ..m("decimal")
        },
        "date" => m("date"),
        "time" => Mapped {
            timezone: Some(false),
            ..m("time")
        },
        "datetime" | "timestamp" => Mapped {
            timezone: Some(false),
            native: Some(declared.clone()),
            ..m("datetime")
        },
        "json" => m("json"),
        "uuid" => m("uuid"),
        other => {
            // SQLite's affinity rules, in their order
            if other.contains("int") {
                int(64)
            } else if other.contains("char") || other.contains("clob") || other.contains("text") {
                Mapped {
                    native: Some(declared.clone()),
                    ..m("string")
                }
            } else if other.contains("blob") {
                Mapped {
                    native: Some(declared.clone()),
                    ..m("binary")
                }
            } else if other.contains("real") || other.contains("floa") || other.contains("doub") {
                Mapped {
                    bits: Some(64),
                    native: Some(declared.clone()),
                    ..m("float")
                }
            } else {
                Mapped {
                    native: Some(declared.clone()),
                    unknown: true,
                    ..m("string")
                }
            }
        }
    }
}
