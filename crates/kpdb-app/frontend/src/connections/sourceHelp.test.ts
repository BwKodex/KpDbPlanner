import { describe, expect, it } from "vitest";
import type { SourceInput } from "../generated/SourceInput";
import { checkSource, dialectHint, helpFor, relativeTo, suggestName } from "./sourceHelp";

const src = (o: Partial<SourceInput>): SourceInput => ({
  name: "shop",
  kind: "django",
  dialect: "postgresql",
  path: "../backend",
  connection: null,
  include: [],
  exclude: [],
  ...o,
});

describe("what to point a Source at", () => {
  it("says a Django Source wants the project folder (with manage.py), not just the models file", () => {
    const h = helpFor("django");
    expect(h.label).toBe("Django project folder");
    expect(h.hint).toContain("manage.py");
    expect(h.hint).toContain("models.py");
    expect(h.browse).toBe("folder");
    expect(h.pathRequired).toBe(true);
  });
  it("covers every kind the form offers", () => {
    for (const k of ["ddl", "database", "django", "ef"]) expect(helpFor(k).hint.length).toBeGreaterThan(20);
    expect(helpFor("database").pathRequired).toBe(false);
  });
  it("explains the dialect per kind", () => {
    expect(dialectHint("django")).toMatch(/database the code targets/);
    expect(dialectHint("database")).toMatch(/server/);
  });
});

describe("checkSource", () => {
  it("accepts a complete Django Source", () => {
    expect(checkSource(src({}))).toBeNull();
  });
  it("explains a name the Project cannot use, and suggests one", () => {
    const m = checkSource(src({ name: "My Django App" }))!;
    expect(m).toContain("lowercase letters");
    expect(m).toContain("my-django-app");
  });
  it("needs a name and, for code and SQL Sources, a path", () => {
    expect(checkSource(src({ name: "" }))).toMatch(/name/);
    expect(checkSource(src({ path: null }))).toMatch(/needs a path/);
    expect(checkSource(src({ kind: "ef", path: null }))).toMatch(/needs a path/);
  });
  it("lets a database Source use a connection instead of a path", () => {
    expect(checkSource(src({ kind: "database", path: null, connection: "prod" }))).toBeNull();
    expect(checkSource(src({ kind: "database", path: null, connection: null }))).toMatch(/connection/);
  });
});

describe("suggestName", () => {
  it("makes a name the manifest accepts", () => {
    expect(suggestName("My Django App")).toBe("my-django-app");
    expect(suggestName("  Shop_API!! ")).toBe("shop_api");
    expect(suggestName("???")).toBe("my-source");
  });
});

describe("relativeTo", () => {
  it("makes paths inside the Project relative", () => {
    expect(relativeTo("/work/shop", "/work/shop/db/schema.sql")).toBe("db/schema.sql");
  });
  it("walks up to a sibling folder", () => {
    expect(relativeTo("/work/shop", "/work/backend")).toBe("../backend");
    expect(relativeTo("/work/shop/models", "/work/backend/app")).toBe("../../backend/app");
  });
  it("handles Windows paths and keeps another drive absolute", () => {
    expect(relativeTo("C:\\work\\shop", "C:\\work\\backend")).toBe("../backend");
    expect(relativeTo("C:\\work\\shop", "D:\\code\\backend")).toBe("D:\\code\\backend");
  });
  it("keeps the picked path when there is no Project folder or no shared root", () => {
    expect(relativeTo(null, "/a/b")).toBe("/a/b");
    expect(relativeTo("relative/dir", "/a/b")).toBe("/a/b");
  });
  it("is '.' for the Project folder itself", () => {
    expect(relativeTo("/work/shop", "/work/shop")).toBe(".");
  });
});
