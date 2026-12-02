// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import type { ConnectionDto } from "../generated/ConnectionDto";
import type { ConnectionInput } from "../generated/ConnectionInput";
import type { ManifestSections } from "../generated/ManifestSections";
import { ConnectionsPanel, type ConnectionsApi } from "./panel";
import { SectionsPanel, type SectionsApi } from "./sections";

const flush = () => new Promise((r) => setTimeout(r, 0));

function connections(initial: ConnectionDto[] = []) {
  let list = [...initial];
  const api: ConnectionsApi = {
    list: vi.fn(async () => list),
    save: vi.fn(async (c: ConnectionInput) => {
      const dto: ConnectionDto = {
        name: c.name,
        dialect: c.dialect,
        host: c.host,
        port: c.port,
        database: c.database,
        user: c.user,
        has_secret: !!c.password,
      };
      list = [...list.filter((x) => x.name !== c.name), dto];
      return dto;
    }),
    remove: vi.fn(async (name: string) => {
      list = list.filter((x) => x.name !== name);
    }),
  };
  const host = document.createElement("div");
  document.body.appendChild(host);
  const panel = new ConnectionsPanel(host, api, { say: () => {} });
  return { host, api, panel };
}

const input = (host: HTMLElement, name: string) => host.querySelector<HTMLInputElement>(`[name=${name}]`)!;

const fill = (host: HTMLElement, v: Record<string, string>) => {
  for (const [k, val] of Object.entries(v)) {
    const e = host.querySelector<HTMLInputElement | HTMLSelectElement>(`[name=${k}]`)!;
    e.value = val;
    e.dispatchEvent(new Event("input"));
  }
};

describe("ConnectionsPanel", () => {
  it("the password field is a password field and the password is sent once, then cleared", async () => {
    const { host, api } = connections();
    await flush();
    expect(input(host, "password").type).toBe("password");
    fill(host, { name: "prod", dialect: "postgresql", host: "db", port: "5432", database: "shop", user: "app", password: "s3cret" });
    host.querySelector<HTMLButtonElement>(".b-save")!.click();
    await flush();
    expect(api.save).toHaveBeenCalledWith(expect.objectContaining({ name: "prod", password: "s3cret", port: 5432 }));
    expect(input(host, "password").value).toBe("");
    expect(host.textContent).not.toContain("s3cret");
    expect(host.textContent).toContain("password in the OS keychain");
  });

  it("editing a connection never shows its password and keeps it unless a new one is typed", async () => {
    const { host, api } = connections([
      { name: "prod", dialect: "postgresql", host: "db", port: 5432, database: "shop", user: "app", has_secret: true },
    ]);
    await flush();
    host.querySelector<HTMLButtonElement>(".b-edit")!.click();
    expect(input(host, "name").value).toBe("prod");
    expect(input(host, "password").value).toBe("");
    expect(input(host, "password").placeholder).toContain("unchanged");
    host.querySelector<HTMLButtonElement>(".b-save")!.click();
    await flush();
    expect((api.save as ReturnType<typeof vi.fn>).mock.calls[0][0].password).toBeNull();
  });

  it("deleting asks the core to remove the connection and its secret", async () => {
    const { host, api } = connections([
      { name: "prod", dialect: "postgresql", host: "db", port: null, database: "shop", user: null, has_secret: true },
    ]);
    await flush();
    host.querySelector<HTMLButtonElement>(".b-delete")!.click();
    await flush();
    expect(api.remove).toHaveBeenCalledWith("prod");
    expect(host.querySelectorAll(".conn").length).toBe(0);
  });
});

describe("SectionsPanel", () => {
  const empty: ManifestSections = { sources: [], targets: [] };
  function sections(initial: ManifestSections = empty, conns: string[] = ["prod", "local"]) {
    let cur = initial;
    const api: SectionsApi = {
      sections: vi.fn(async () => cur),
      setSource: vi.fn(async (s) => {
        cur = { ...cur, sources: [...cur.sources.filter((x) => x.name !== s.name), s] };
      }),
      removeSource: vi.fn(async () => {}),
      setTarget: vi.fn(async (name, toml) => {
        cur = { ...cur, targets: [...cur.targets.filter((x) => x.name !== name), { name, toml }] };
      }),
      removeTarget: vi.fn(async () => {}),
      connectionNames: vi.fn(async () => conns),
    };
    const host = document.createElement("div");
    document.body.appendChild(host);
    const panel = new SectionsPanel(host, api, { say: () => {} });
    return { host, api, panel };
  }

  it("saves a Source with include and exclude patterns", async () => {
    const { host, api } = sections();
    await flush();
    fill(host, { name: "legacy", kind: "ddl", dialect: "postgresql", path: "db", include: "public.*, sales.*", exclude: "*_old" });
    host.querySelector<HTMLButtonElement>(".b-save-source")!.click();
    await flush();
    expect(api.setSource).toHaveBeenCalledWith({
      name: "legacy",
      kind: "ddl",
      dialect: "postgresql",
      path: "db",
      connection: null,
      include: ["public.*", "sales.*"],
      exclude: ["*_old"],
    });
    expect(host.textContent).toContain("legacy");
  });

  it("a live Source picks a saved connection by name; a URL cannot be typed", async () => {
    const { host, api } = sections();
    await flush();
    const conn = host.querySelector<HTMLSelectElement>("[name=connection]")!;
    expect(conn.tagName).toBe("SELECT");
    expect([...conn.options].map((o) => o.value)).toEqual(["", "prod", "local"]);
    fill(host, { name: "app", kind: "database", dialect: "postgresql", connection: "prod" });
    host.querySelector<HTMLButtonElement>(".b-save-source")!.click();
    await flush();
    expect(api.setSource).toHaveBeenCalledWith(expect.objectContaining({ connection: "prod", path: null }));
  });

  it("edits an export Target's settings as TOML", async () => {
    const { host, api } = sections({ sources: [], targets: [{ name: "django", toml: 'default_app = "core"\n' }] });
    await flush();
    const ta = host.querySelector<HTMLTextAreaElement>("[name=target-toml]")!;
    expect(ta.value).toContain("default_app");
    ta.value = 'default_app = "shop"\n';
    host.querySelector<HTMLButtonElement>(".b-save-target")!.click();
    await flush();
    expect(api.setTarget).toHaveBeenCalledWith("django", 'default_app = "shop"\n');
  });

  it("shows the core's refusal instead of failing silently", async () => {
    const say = vi.fn();
    const api: SectionsApi = {
      sections: async () => empty,
      setSource: vi.fn(async () => {
        throw { diagnostics: [{ severity: "error", code: "KP1630", message: "bad source", file: null, line: null, id_path: null }] };
      }),
      removeSource: async () => {},
      setTarget: async () => {},
      removeTarget: async () => {},
      connectionNames: async () => [],
    };
    const host = document.createElement("div");
    new SectionsPanel(host, api, { say });
    await flush();
    fill(host, { name: "x", kind: "ddl", dialect: "postgresql", path: "db/schema.sql" });
    host.querySelector<HTMLButtonElement>(".b-save-source")!.click();
    await flush();
    expect(say).toHaveBeenCalledWith(expect.stringContaining("bad source"), true);
  });
});
