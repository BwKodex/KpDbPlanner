// What each kind of import Source needs, in the words the form shows, plus
// the checks and path handling around the Source form. Pure functions, so
// they are tested without a page.
import type { SourceInput } from "../generated/SourceInput";

export type Browse = "folder" | "file" | null;

export interface KindHelp {
  /** The label of the Path field. */
  label: string;
  placeholder: string;
  /** One or two sentences under the field: what to point at. */
  hint: string;
  /** What the Browse button picks (`null`: no button). */
  browse: Browse;
  /** Whether the Source cannot be saved without a path. */
  pathRequired: boolean;
}

export const KIND_HELP: Record<string, KindHelp> = {
  django: {
    label: "Django project folder",
    placeholder: "../shop-backend",
    hint: "The folder that holds manage.py and your apps. Every app's models.py (or models/ package) below it is read; migrations, virtual environments and hidden folders are skipped. Pointing at a single app folder, or at one models.py file, also works.",
    browse: "folder",
    pathRequired: true,
  },
  ef: {
    label: "EF Core project folder",
    placeholder: "../Shop.Data",
    hint: "The folder with your entity classes and DbContext. Every .cs file below it is read; bin, obj and Migrations are skipped. A single .cs file also works.",
    browse: "folder",
    pathRequired: true,
  },
  ddl: {
    label: "SQL file or folder",
    placeholder: "db/schema.sql",
    hint: "A .sql file with CREATE statements, or a folder of them (searched recursively).",
    browse: "file",
    pathRequired: true,
  },
  database: {
    label: "Database file (SQLite only)",
    placeholder: "",
    hint: "For a database server, leave this empty and pick a saved connection below. For SQLite you can give the database file instead.",
    browse: "file",
    pathRequired: false,
  },
};

export const FALLBACK_HELP: KindHelp = KIND_HELP.ddl;

export function helpFor(kind: string): KindHelp {
  return KIND_HELP[kind] ?? FALLBACK_HELP;
}

/** The dialect field means different things per kind; one line says which. */
export function dialectHint(kind: string): string {
  if (kind === "django" || kind === "ef") return "The database the code targets (it decides the native types and how SQL is read).";
  if (kind === "ddl") return "The SQL dialect of the file.";
  return "The kind of database server.";
}

const SLUG = /^[a-z0-9_-]+$/;

/** A problem with the form, in words for the user, before it is sent (`null`: fine). */
export function checkSource(s: SourceInput): string | null {
  if (!s.name) return "Give the Source a name.";
  if (!SLUG.test(s.name)) {
    return `The name "${s.name}" can only use lowercase letters, digits, "_" and "-" (it also names the Baseline file). For example: ${suggestName(s.name)}.`;
  }
  const help = helpFor(s.kind);
  if (help.pathRequired && !s.path) {
    return `A ${s.kind} Source needs a path: ${help.label.toLowerCase()}.`;
  }
  if (s.kind === "database" && !s.path && !s.connection) {
    return "A database Source needs a saved connection (or, for SQLite, a database file).";
  }
  return null;
}

/** `My Django App` -> `my-django-app`. */
export function suggestName(text: string): string {
  const slug = text
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return slug || "my-source";
}

const segments = (p: string) => p.replace(/\\/g, "/").split("/").filter((s) => s !== "" && s !== ".");

/**
 * `target` as a path relative to the Project folder when they share a root
 * (`../shop-backend`, `db/schema.sql`), else `target` as picked. A relative
 * path travels with the Project when it is shared; an absolute one is this
 * machine's.
 */
export function relativeTo(projectDir: string | null, target: string): string {
  if (!projectDir) return target;
  const base = segments(projectDir);
  const to = segments(target);
  const drive = (p: string) => (/^[A-Za-z]:/.test(p) ? p.slice(0, 2).toLowerCase() : "");
  if (drive(projectDir) !== drive(target)) return target; // another drive: no relative path
  let common = 0;
  while (common < base.length && common < to.length && base[common] === to[common]) common++;
  if (common === 0) return target;
  const up = base.slice(common).map(() => "..");
  const rest = to.slice(common);
  const rel = [...up, ...rest].join("/");
  return rel === "" ? "." : rel;
}
