# KpDbPlanner

An application for visualizing and managing database schemas, from a handful of tables to thousands.

## Language

**Project**:
The whole stored schema on disk, whether held in one file or split across several.
_Avoid_: Schema file, workspace, document

**Object**:
Anything a Group can contain and an Id can identify: a Table, view, stored procedure, trigger, enum or sequence. Ids of Objects are unique across the whole Project.
_Avoid_: Element, entity, item

**Table**:
A kind of Object: a database table, with a display name and a db name.
_Avoid_: Entity, model (these are export-target words)

**Field**:
A column of a Table.
_Avoid_: Column, attribute, property

**Logical type**:
A database-agnostic Field type from a small closed set (boolean, integer, decimal, float, string, binary, date, time, datetime, uuid, json, enum); the basis for every export.
_Avoid_: Data type, column type, SQL type

**Native type**:
A dialect-specific type kept verbatim on a Field for one Dialect; wins over the Logical type when exporting for that Dialect.
_Avoid_: Raw type, override type

**Dialect**:
One of the five supported SQL databases: mssql, postgresql, mysql, mariadb, sqlite.
_Avoid_: Engine, flavour, database type

**Target**:
A code or schema format a Project is exported to and, for Django and EF, synced with: Django, EF, json-schema.
_Avoid_: Output, destination, framework

**Baseline**:
The stored snapshot of the last synced state of a Project and a Target, used to tell which side changed.
_Avoid_: Lockfile, checkpoint

**Source**:
A named place a Project imports from: a live database, a folder of SQL DDL, or Django/EF code. Each Source has its own Baseline.
_Avoid_: Origin, input. (A live database Source reads through a **Connection**; the Connection is only the endpoint, not the Source.)

**Connection**:
A saved endpoint for a live database (Dialect, host, port, database, user) together with a reference to its credential. Secrets live only in the OS keychain, never in a Project, a Baseline or the app settings. A Source of kind database refers to a Connection by name; a Connection is not a Source and has no Baseline.
_Avoid_: Source, data source, login

**Plan**:
The reviewable list of changes that a sync or import would make, shown before anything is written.
_Avoid_: Diff, preview, changeset

**Diagnostic**:
A single reported problem or note, with a severity (error or warning), a stable code, a message and a location (file, line, Id path).
_Avoid_: Error, issue, lint

**Format version**:
The single integer in a Project's manifest that says which version of the file format the whole Project folder uses; it changes only when an older reader could misread a file.
_Avoid_: Schema version, file version

**Group**:
A visual and logical container of Objects and other Groups; can be nested and collapsed. Each Object belongs to exactly one Group (or the Project root); Groups form a strict tree. In split storage a Group is a directory and file location is membership.
_Avoid_: Folder, cluster, module

**Id**:
The immutable, human-readable slug that identifies an Object, Field or Group (Group and Object Ids share one namespace); separate from its db name and display name, and not reused while a Baseline or Layout still refers to it.
_Avoid_: Key, uuid, name

**Layout**:
A named, saved arrangement of the Project in the visualizer: positions (relative to the parent Group), Group colour overrides, and which Groups and Objects are hidden or collapsed. Sizes are always derived, never stored. A Project can have several Layouts, each in its own file.
_Avoid_: Diagram state, view state

**Guide**:
The `KPDB_GUIDE.md` that every Project carries: the format and commands an AI agent needs, written by `kpdb init` and refreshed by `kpdb migrate`.
_Avoid_: Readme, manual, docs

**Agent skill**:
The instructions that tell an AI agent how to edit a Project, saved into a repository on request; separate from the Guide, which lives inside the Project.
_Avoid_: Plugin, prompt, extension
