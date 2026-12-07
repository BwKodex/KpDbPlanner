<!-- kpdb-agent-skill: saved by `kpdb skill install`, updated by running it again; delete this line to keep your own edits -->
# KpDbPlanner format reference

Facts that `kpdb validate` only reveals by failing. For the full key list run `kpdb schema`.

## Table

```toml
[tables.customer]                  # Id: slug, immutable
group = "sales"                    # single-file Projects only
db_name = "Customer"               # the real table name
display_name = "Customer"          # what the canvas shows
comment = "Markdown allowed."
primary_key = ["id"]               # list, so composite keys work

[tables.customer.fields.id]
type = "integer"                   # Logical type, see below
bits = 32
identity = true

[tables.customer.fields.email]
type = "string"
length = 255
db_name = "email"

[tables.customer.fields.status]
type = "enum"
enum = "customer_status"           # Id of an [enums.*] Object
nullable = true

[tables.customer.fields.active.default]
value = false                      # or: expression = "now()"  /  sequence = "<id>"

[tables.customer.unique.uq_email]
fields = ["email"]

[tables.customer.indexes.ix_email]
fields = ["email"]
unique = false

[tables.customer.checks.ck_age]
expression = "age >= 0"

[tables.order.foreign_keys.fk_customer_id]
fields = ["customer_id"]
references = "customer"            # Table Id
references_fields = ["id"]         # optional: default is the target's primary_key
on_delete = "cascade"              # no_action | restrict | cascade | set_null | set_default
on_update = "no_action"
```

- **Logical types:** boolean, integer, decimal, float, string, binary, date, time, datetime, uuid, json, enum.
- **Sizes:** `bits`/`unsigned` for integer, `length` for string and binary, `precision`/`scale` for decimal, `timezone` for datetime.
- **Native type per dialect** wins over the Logical type: `native = { postgresql = "citext" }` (dialects: mssql, postgresql, mysql, mariadb, sqlite).
- **Constraint Ids** (`uq_…`, `ix_…`, `fk_…`, `ck_…`) are unique within their Table.
- A foreign key's column types differing from the target's key is a warning.

## Other Objects

```toml
[enums.customer_status]
[enums.customer_status.values.active]      # key = the stored name
value = "A"                                # optional stored value
display_name = "Active"

[views.active_customer]
depends_on = ["customer"]          # Object Ids the view reads
definition = "SELECT * FROM customer WHERE active"

[triggers.trg_customer_audit]
table = "customer"                 # required
timing = "after"                   # before | after | instead_of
events = ["insert", "update"]      # insert | update | delete
definition = "..."

[sequences.seq_invoice_no]
start = 1000
increment = 1

[procedures.sp_close_month]
definition = "..."
```

Every Object takes `group`, `db_name`, `display_name`, `comment`.

## Groups

```toml
[groups.sales]                     # kpdb.toml; nest with [groups.sales.groups.eu]
display_name = "Sales"
comment = "..."
color = "teal"                     # palette name, #rrggbb or hsl(210, 50%, 40%)
```

Split Project: `<group>/group.toml` holds those keys at the top, then the Group's Objects as `[tables.x]`; sub-Groups are sub-folders. Palette names: red, orange, amber, yellow, lime, green, teal, cyan, blue, indigo, purple, pink, brown, gray.

## Layouts (`layouts/<name>.toml`)

```toml
format_version = 1

[entries.customer]
parent = "sales"       # Group the position is relative to; "" is the root
x = 16                 # whole numbers on a grid of 8
y = 40
color = "#2f7dff"      # colour override for this Layout
text_color = "#ffffff" # text colour set by hand; absent = black or white for best contrast
hidden = true
collapsed = true
```

Objects without an entry are placed automatically. Sizes are derived.

## Diagnostics

`kpdb validate --json` gives `code`, `message`, `file`, `line`, `id_path`. Exit code 0 = ok, 1 = errors found, 2 = bad arguments. A message ends with `(display name: …)` when the element has a display name. `KP0900` is an unknown key: look for a misplaced key (it sits under the wrong `[table]` header) or a typo; `x-` keys are exempt.
