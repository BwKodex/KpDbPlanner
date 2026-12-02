// @vitest-environment jsdom
import html from "../index.html?raw";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Editing, type EditingApi } from "./editing";
import type { ProjectSummary } from "./generated/ProjectSummary";
import type { Status } from "./generated/Status";

const status = (o: Partial<Status> = {}): Status => ({ dirty: false, can_undo: false, can_redo: false, errors: 0, warnings: 0, ...o });
const summary = {
  name: "shop",
  groups: [{ id: "sales", display_name: "Sales", children: [] }],
  objects: [{ id: "order", kind: "table", group: "sales", db_name: "order", display_name: "Order", field_count: 1 }],
} as unknown as ProjectSummary;

let api: EditingApi;
let settings: Record<string, unknown>;
let state: { summary: ProjectSummary | null; status: Status | null };
let messages: string[];
let navigated: string[];
let ed: Editing;

function fakeApi(over: Partial<EditingApi> = {}): EditingApi {
  return {
    undo: vi.fn(async () => ({}) as never),
    redo: vi.fn(async () => ({}) as never),
    save: vi.fn(async () => ({}) as never),
    saveOverwriting: vi.fn(async () => ({}) as never),
    changedOnDisk: vi.fn(async () => ["kpdb.toml"]),
    edit: vi.fn(async () => ({ revision: 1, changed_ids: ["new_table"], reset: false, status: status() })),
    inspector: vi.fn(async (id: string) => ({ id, kind: "table", display_name: id, attrs: [], enum_values: [], table: null, group: null, db_name: id, comment: null, color: null, child_groups: 0, child_objects: 0 }) as never),
    impact: vi.fn(async () => ({ id: "x", references: [], contained_objects: 0 })),
    diagnostics: vi.fn(async () => [
      { severity: "error", code: "KP0100", message: "broken", file: "kpdb.toml", line: 3, id_path: "order.id" },
    ]),
    getSetting: vi.fn(async (k: string) => settings[k]),
    setSetting: vi.fn(async (k: string, v: unknown) => void (settings[k] = v)),
    ...over,
  } as unknown as EditingApi;
}

function build(over: Partial<EditingApi> = {}) {
  document.body.innerHTML = html.slice(html.indexOf("<body>") + 6, html.indexOf("<script"));
  api = fakeApi(over);
  ed = new Editing({
    api,
    getState: () => state,
    report: (m) => messages.push(m),
    selectOnCanvas: () => {},
    reveal: (id) => navigated.push(id),
    doc: document,
  });
}
const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

beforeEach(() => {
  settings = {};
  state = { summary, status: status() };
  messages = [];
  navigated = [];
  build();
});

describe("save and the unsaved indicator", () => {
  it("shows the unsaved indicator and enables Save only while there are unsaved edits", () => {
    ed.refresh();
    expect($("dirty").hidden).toBe(true);
    expect($<HTMLButtonElement>("save").disabled).toBe(true);
    state.status = status({ dirty: true, can_undo: true });
    ed.refresh();
    expect($("dirty").hidden).toBe(false);
    expect($<HTMLButtonElement>("save").disabled).toBe(false);
    expect($<HTMLButtonElement>("undo").disabled).toBe(false);
    expect($<HTMLButtonElement>("redo").disabled).toBe(true);
  });

  it("saves from the button and from Ctrl+S", async () => {
    state.status = status({ dirty: true });
    ed.refresh();
    $("save").click();
    await vi.waitFor(() => expect(api.save).toHaveBeenCalledTimes(1));
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "s", ctrlKey: true, cancelable: true }));
    await vi.waitFor(() => expect(api.save).toHaveBeenCalledTimes(2));
  });

  it("asks before overwriting files changed on disk, naming them", async () => {
    const conflict = { diagnostics: [{ severity: "error", code: "KP1502", message: "x" }] };
    build({ save: vi.fn(async () => Promise.reject(conflict)) });
    state.status = status({ dirty: true });
    ed.refresh();
    $("save").click();
    await vi.waitFor(() => expect(document.querySelector(".dialog")).not.toBeNull());
    expect(document.querySelector(".dialog")!.textContent).toContain("kpdb.toml");
    expect(api.saveOverwriting).not.toHaveBeenCalled();
    document.querySelector<HTMLButtonElement>("[data-action='confirm']")!.click();
    await vi.waitFor(() => expect(api.saveOverwriting).toHaveBeenCalled());
  });
});

describe("undo and redo", () => {
  it("work from the toolbar and the keyboard, but not inside a text field", async () => {
    state.status = status({ dirty: true, can_undo: true });
    ed.refresh();
    $("undo").click();
    await vi.waitFor(() => expect(api.undo).toHaveBeenCalledTimes(1));
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "z", metaKey: true }));
    await vi.waitFor(() => expect(api.undo).toHaveBeenCalledTimes(2));
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Z", ctrlKey: true, shiftKey: true }));
    await vi.waitFor(() => expect(api.redo).toHaveBeenCalledTimes(1));
    const input = document.createElement("input");
    document.body.append(input);
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "z", ctrlKey: true, bubbles: true }));
    await new Promise((r) => setTimeout(r, 10));
    expect(api.undo).toHaveBeenCalledTimes(2);
  });
});

describe("autosave setting", () => {
  it("is read from the app settings and written back when toggled", async () => {
    settings.autosave = true;
    build();
    await ed.loadSettings();
    expect($<HTMLInputElement>("autosave").checked).toBe(true);
    $<HTMLInputElement>("autosave").checked = false;
    $<HTMLInputElement>("autosave").dispatchEvent(new Event("change"));
    await vi.waitFor(() => expect(settings.autosave).toBe(false));
  });

  it("saves after a change when on, and not when off", async () => {
    vi.useFakeTimers();
    ed.autosave.enabled = true;
    state.status = status({ dirty: true });
    ed.refresh();
    await vi.advanceTimersByTimeAsync(5000);
    expect(api.save).toHaveBeenCalledTimes(1);
    ed.autosave.enabled = false;
    ed.refresh();
    await vi.advanceTimersByTimeAsync(5000);
    expect(api.save).toHaveBeenCalledTimes(1);
    vi.useRealTimers();
  });
});

describe("problems panel", () => {
  it("shows the counts, opens on click with every Diagnostic, and navigates to the Object", async () => {
    state.status = status({ errors: 1, warnings: 2 });
    ed.refresh();
    expect($("problems").dataset.tip).toBe("Problems: 1 error, 2 warnings");
    expect($("problems").querySelector(".badge.err")!.textContent).toBe("1");
    expect($("problems").querySelector(".badge.warn")!.textContent).toBe("2");
    expect($("problems-panel").hidden).toBe(true);
    $("problems").click();
    await vi.waitFor(() => expect($("problems-panel").hidden).toBe(false));
    await vi.waitFor(() => expect($("problems-panel").textContent).toContain("KP0100"));
    $("problems-panel").querySelector<HTMLElement>("li.link")!.click();
    await vi.waitFor(() => expect(api.inspector).toHaveBeenCalledWith("order"));
    await vi.waitFor(() => expect(navigated).toEqual(["order"]));
  });

  it("refreshes the list on a change while it is open", async () => {
    ed.refresh(); // the problems button is off until a Project's status has arrived
    $("problems").click();
    await vi.waitFor(() => expect(api.diagnostics).toHaveBeenCalledTimes(1));
    await ed.handleChange({ revision: 2, changed_ids: [], reset: false, status: status() });
    expect(api.diagnostics).toHaveBeenCalledTimes(2);
  });
});

describe("adding", () => {
  it("adds a Table in the inspected Group and then inspects it", async () => {
    (api.inspector as ReturnType<typeof vi.fn>).mockResolvedValueOnce({ id: "sales", kind: "group", display_name: "Sales", attrs: [], enum_values: [], table: null, group: null, db_name: null, comment: null, color: null, child_groups: 0, child_objects: 0 });
    await ed.inspect("sales");
    $("add-table").click();
    await vi.waitFor(() => expect(api.edit).toHaveBeenCalledWith({ type: "add_table", group: "sales", id: null, db_name: null, display_name: null }));
    await vi.waitFor(() => expect(api.inspector).toHaveBeenLastCalledWith("new_table"));
  });

  it("asks for a new Group without choosing an Id, so repeated clicks cannot clash", async () => {
    $("add-group").click();
    $("add-group").click();
    await vi.waitFor(() => expect(api.edit).toHaveBeenCalledTimes(2));
    expect(api.edit).toHaveBeenNthCalledWith(1, { type: "add_group", id: null, parent: null, display_name: null });
    expect(api.edit).toHaveBeenNthCalledWith(2, { type: "add_group", id: null, parent: null, display_name: null });
  });
});
