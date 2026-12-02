//! Payloads of the editing commands (inspector, edits, impact). Kept apart
//! from `dto` so the editing surface grows without reshaping the read side.
//! TypeScript is generated from these too (see `dto::typescript_files`).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `(file name, TypeScript source)` for every type here.
pub fn edit_typescript_files() -> Vec<(String, String)> {
    let cfg = ts_rs::Config::new();
    macro_rules! files {
        ($($t:ty),* $(,)?) => {
            vec![$((
                format!("{}.ts", <$t as TS>::name(&cfg)),
                <$t as TS>::export_to_string(&cfg).expect("exportable"),
            )),*]
        };
    }
    files![
        Attr,
        FieldTarget,
        EditRequest,
        AttrValue,
        FieldInspector,
        ConstraintRow,
        ForeignKeyRow,
        TableInspector,
        EnumValueRow,
        Inspector,
        ReferenceDto,
        Impact,
    ]
}

/// One attribute of an Object, Field or Group set by name. `value: null`
/// removes the attribute. Values are text, parsed by the command layer:
/// booleans are `true`/`false`, numbers are decimal, lists are
/// comma-separated. A value that does not parse is refused with `KP1530`.
///
/// Keys by target:
/// * Field: `type`, `nullable`, `identity`, `length`, `bits`, `precision`,
///   `scale`, `unsigned`, `timezone`, `enum`, `default_value`,
///   `default_expression`, `default_sequence`, `db_name`, `display_name`,
///   `comment`. (`default_value` is a boolean, integer, decimal or text,
///   in that order of preference.)
/// * Table and other Objects: `db_name`, `display_name`, `comment`, and per
///   kind `definition`, `depends_on`, `table`, `timing`, `events`, `start`,
///   `increment`, `min_value`, `max_value`, `cycle`.
/// * Group: `display_name`, `comment`, `color`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Attr {
    pub key: String,
    pub value: Option<String>,
}

/// An edit, applied through the command layer as one undoable step (a
/// create-missing foreign key is still one step). Refused edits reject with
/// a `CommandError` and change nothing.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EditRequest {
    AddTable {
        group: Option<String>,
        id: Option<String>,
        db_name: Option<String>,
        display_name: Option<String>,
    },
    /// `kind` is an Object kind name (`view`, `enum`, ...).
    AddObject {
        kind: String,
        group: Option<String>,
        id: Option<String>,
        attrs: Vec<Attr>,
        enum_values: Vec<String>,
    },
    /// Set (or, with `null`, clear) the colour of a Table or other Object in
    /// the active Layout.
    SetLayoutColor {
        id: String,
        color: Option<String>,
    },
    /// Set (or, with `null`, clear) the text colour of a Group or Object in
    /// the active Layout.
    SetLayoutTextColor {
        id: String,
        color: Option<String>,
    },
    /// Any Object, tables included.
    EditObject {
        id: String,
        attrs: Vec<Attr>,
    },
    /// Delete any Object. Without `remove_references`, a delete that others
    /// still refer to is refused (`KP0800`); show `impact` first.
    DeleteObject {
        id: String,
        remove_references: bool,
    },
    MoveObject {
        id: String,
        to: Option<String>,
    },
    SetEnumValue {
        enum_id: String,
        key: String,
        value: Option<String>,
        display_name: Option<String>,
    },
    DeleteEnumValue {
        enum_id: String,
        key: String,
    },
    AddField {
        table: String,
        id: String,
        ty: String,
        attrs: Vec<Attr>,
    },
    EditField {
        table: String,
        id: String,
        attrs: Vec<Attr>,
    },
    DeleteField {
        table: String,
        id: String,
    },
    SetPrimaryKey {
        table: String,
        fields: Vec<String>,
    },
    AddUnique {
        table: String,
        id: String,
        fields: Vec<String>,
        db_name: Option<String>,
    },
    AddIndex {
        table: String,
        id: String,
        fields: Vec<String>,
        unique: bool,
        db_name: Option<String>,
    },
    AddCheck {
        table: String,
        id: String,
        expression: String,
        db_name: Option<String>,
    },
    /// `kind`: `unique`, `index`, `check` or `foreign_key`.
    DeleteConstraint {
        table: String,
        kind: String,
        id: String,
    },
    AddForeignKey {
        table: String,
        id: String,
        fields: Vec<String>,
        references: String,
        /// Empty: the referenced Table's primary key.
        references_fields: Vec<String>,
        on_delete: Option<String>,
        on_update: Option<String>,
        db_name: Option<String>,
        /// Create a column named in `fields` that the Table lacks.
        create_missing: bool,
    },
    /// Sets both actions; `null` removes one.
    EditForeignKey {
        table: String,
        id: String,
        on_delete: Option<String>,
        on_update: Option<String>,
    },
    /// `id: null` picks a free one (`group`, `group_2`, ...).
    AddGroup {
        id: Option<String>,
        parent: Option<String>,
        display_name: Option<String>,
    },
    EditGroup {
        id: String,
        attrs: Vec<Attr>,
    },
    /// Contents move to the parent Group unless `delete_contents`.
    DeleteGroup {
        id: String,
        delete_contents: bool,
        remove_references: bool,
    },
    /// The same Object attributes on many Objects (`Attr` keys of an
    /// Object), one undo step, all or nothing.
    BulkEditObjects {
        ids: Vec<String>,
        attrs: Vec<Attr>,
    },
    /// The same Field attributes on many Fields (`Attr` keys of a Field).
    BulkEditFields {
        targets: Vec<FieldTarget>,
        attrs: Vec<Attr>,
    },
    /// Move many Objects into one Group (`null`: the root).
    BulkMoveObjects {
        ids: Vec<String>,
        to: Option<String>,
    },
    /// Delete many Objects; references among them do not count. Show
    /// `impact_many` first.
    BulkDeleteObjects {
        ids: Vec<String>,
        remove_references: bool,
    },
}

/// A Field named by its Table.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct FieldTarget {
    pub table: String,
    pub field: String,
}

/// A kind-specific attribute of an Object, ready for a form input.
#[derive(Debug, Clone, Serialize, TS)]
pub struct AttrValue {
    /// The key an `Attr` edit uses.
    pub key: String,
    pub label: String,
    /// `None`: not set. Lists are comma-separated.
    pub value: Option<String>,
    pub multiline: bool,
}

/// Everything about one Field the inspector edits.
#[derive(Debug, Clone, Serialize, TS)]
pub struct FieldInspector {
    pub id: String,
    pub ty: String,
    pub bits: Option<u32>,
    pub unsigned: Option<bool>,
    pub length: Option<u32>,
    pub precision: Option<u32>,
    pub scale: Option<u32>,
    pub timezone: Option<bool>,
    pub enum_ref: Option<String>,
    pub nullable: bool,
    pub identity: bool,
    /// `none`, `value`, `expression` or `sequence`.
    pub default_kind: String,
    pub default_text: Option<String>,
    pub db_name: Option<String>,
    pub display_name: Option<String>,
    pub comment: Option<String>,
    pub primary_key: bool,
}

/// A unique constraint, index or check.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ConstraintRow {
    pub id: String,
    pub fields: Vec<String>,
    /// Indexes only.
    pub unique: bool,
    /// Checks only.
    pub expression: Option<String>,
    pub db_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct ForeignKeyRow {
    pub id: String,
    pub fields: Vec<String>,
    pub references: String,
    pub references_fields: Vec<String>,
    pub on_delete: Option<String>,
    pub on_update: Option<String>,
    pub db_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct TableInspector {
    pub fields: Vec<FieldInspector>,
    pub primary_key: Vec<String>,
    pub unique: Vec<ConstraintRow>,
    pub indexes: Vec<ConstraintRow>,
    pub checks: Vec<ConstraintRow>,
    pub foreign_keys: Vec<ForeignKeyRow>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct EnumValueRow {
    pub key: String,
    pub value: String,
    pub display_name: Option<String>,
}

/// An Object or Group with everything the inspector can edit. Loaded when
/// selected and thrown away on a change event, like `ObjectDetails`.
#[derive(Debug, Clone, Serialize, TS)]
pub struct Inspector {
    pub id: String,
    /// `group` or an Object kind.
    pub kind: String,
    /// The Group it sits in (for a Group: its parent). `None`: the root.
    pub group: Option<String>,
    pub db_name: Option<String>,
    pub display_name: String,
    pub comment: Option<String>,
    /// The colour as written: a Group's own, or an Object's in the active
    /// Layout.
    pub color: Option<String>,
    /// The text colour set by hand in the active Layout (a Group's or an
    /// Object's); absent when it is chosen automatically.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text_color: Option<String>,
    /// Kind-specific attributes of views, procedures, triggers, sequences.
    pub attrs: Vec<AttrValue>,
    pub table: Option<TableInspector>,
    pub enum_values: Vec<EnumValueRow>,
    /// Groups: sub-Groups and Objects anywhere inside.
    pub child_groups: u32,
    pub child_objects: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct ReferenceDto {
    /// `foreign_key`, `view_dependency`, `trigger`, `enum_field`,
    /// `sequence_default` or `layout`.
    pub kind: String,
    pub from: String,
    pub owner: String,
    /// A confirmed delete can remove it.
    pub removable: bool,
}

/// What a delete would affect; show it before asking to confirm.
#[derive(Debug, Clone, Serialize, TS)]
pub struct Impact {
    pub id: String,
    pub references: Vec<ReferenceDto>,
    /// Groups: Objects anywhere inside.
    pub contained_objects: u32,
}
