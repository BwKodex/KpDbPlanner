// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SourceInput } from "../generated/SourceInput";
import { SectionsPanel, type SectionsApi } from "./sections";

const flush = () => new Promise((r) => setTimeout(r, 0));

let host: HTMLElement;
let said: { text: string; isError: boolean }[];
let api: SectionsApi & { setSource: ReturnType<typeof vi.fn> };
let picked: string | null;

function make(extra: Partial<ConstructorParameters<typeof SectionsPanel>[2]> = {}) {
  host = document.createElement("div");
  document.body.replaceChildren(host);
  said = [];
  api = {
    sections: vi.fn(async () => ({ sources: [], targets: [] })),
    setSource: vi.fn(async () => undefined),
    removeSource: vi.fn(async () => undefined),
    setTarget: vi.fn(async () => undefined),
    removeTarget: vi.fn(async () => undefined),
    connectionNames: vi.fn(async () => []),
  } as never;
  picked = "/work/backend";
  return new SectionsPanel(host, api, {
    say: (text, isError = false) => said.push({ text, isError }),
    projectDir: () => "/work/shop",
    pick: async () => picked,
    ...extra,
  });
}
const field = (name: string) => host.querySelector<HTMLInputElement & HTMLSelectElement>(`[name=${name}]`)!;
const click = (cls: string) => host.querySelector<HTMLButtonElement>(`.${cls}`)!.click();
const type = (name: string, value: string) => {
  const f = field(name);
  f.value = value;
  f.dispatchEvent(new Event("input", { bubbles: true }));
};
const pickKind = (kind: string) => {
  const k = field("kind");
  k.value = kind;
  k.dispatchEvent(new Event("change", { bubbles: true }));
};

beforeEach(() => {
  make();
});

describe("adding a Django Source", () => {
  it("tells the user what to point at: the Django project folder, with manage.py", async () => {
    await flush();
    pickKind("django");
    expect(host.querySelector(".path-hint")!.textContent).toContain("manage.py");
    expect(host.querySelector(".path-hint")!.textContent).toContain("models.py");
    expect(host.querySelector(".lbl")!.parentElement!.parentElement).not.toBeNull();
    const label = [...host.querySelectorAll(".lbl")].find((l) => l.parentElement!.contains(field("path")))!;
    expect(label.textContent).toContain("Django project folder");
    expect(field("path").placeholder).not.toBe("");
    expect(host.querySelector<HTMLButtonElement>(".b-browse")!.textContent).toBe("Browse folder…");
    // and the help follows the kind
    pickKind("ddl");
    expect(host.querySelector(".path-hint")!.textContent).toContain(".sql");
    expect(host.querySelector<HTMLButtonElement>(".b-browse")!.textContent).toBe("Browse file…");
  });

  it("saves a complete Source and says so", async () => {
    await flush();
    type("name", "shop-django");
    pickKind("django");
    type("path", "../backend");
    click("b-save-source");
    await flush();
    expect(api.setSource).toHaveBeenCalledTimes(1);
    const sent: SourceInput = api.setSource.mock.calls[0][0];
    expect(sent).toMatchObject({ name: "shop-django", kind: "django", path: "../backend", connection: null });
    expect(said.at(-1)).toMatchObject({ isError: false });
    expect(said.at(-1)!.text).toContain("shop-django");
    expect(said.at(-1)!.text).toContain("save the Project");
  });

  it("explains a name the Project cannot use instead of silently doing nothing", async () => {
    await flush();
    type("name", "My Django App");
    type("path", "../backend");
    pickKind("django");
    click("b-save-source");
    await flush();
    expect(api.setSource).not.toHaveBeenCalled();
    expect(said.at(-1)).toMatchObject({ isError: true });
    expect(said.at(-1)!.text).toContain("my-django-app");
  });

  it("asks for the path when it is missing", async () => {
    await flush();
    type("name", "shop");
    pickKind("django");
    click("b-save-source");
    await flush();
    expect(api.setSource).not.toHaveBeenCalled();
    expect(said.at(-1)!.text).toMatch(/needs a path/);
  });

  it("shows the core's refusal when it rejects the Source", async () => {
    await flush();
    api.setSource.mockRejectedValueOnce({ diagnostics: [{ code: "KP1630", message: "source kind `x` is not one of ddl" }] });
    type("name", "shop");
    pickKind("django");
    type("path", "../backend");
    click("b-save-source");
    await flush();
    expect(said.at(-1)).toMatchObject({ isError: true });
    expect(said.at(-1)!.text).toContain("KP1630");
  });

  it("Browse fills the path relative to the Project folder", async () => {
    await flush();
    pickKind("django");
    click("b-browse");
    await flush();
    expect(field("path").value).toBe("../backend");
    picked = "/work/shop/vendor/app";
    click("b-browse");
    await flush();
    expect(field("path").value).toBe("vendor/app");
    picked = null; // cancelled: the path stays
    click("b-browse");
    await flush();
    expect(field("path").value).toBe("vendor/app");
  });

  it("has no Browse button when the app cannot show a chooser", async () => {
    make({ pick: undefined });
    await flush();
    pickKind("django");
    expect(host.querySelector<HTMLButtonElement>(".b-browse")!.hidden).toBe(true);
  });
});
