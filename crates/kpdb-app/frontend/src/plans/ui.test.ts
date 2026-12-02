// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

// the dialog talks to the core through these; none of that is under test here
vi.mock("./api", () => ({
  plansApi: new Proxy({}, { get: () => vi.fn(async () => []) }),
  connectionsApi: { list: vi.fn(async () => []), save: vi.fn(), remove: vi.fn() },
  sectionsApi: {
    sections: vi.fn(async () => ({ sources: [], targets: [] })),
    setSource: vi.fn(async () => undefined),
    removeSource: vi.fn(),
    setTarget: vi.fn(),
    removeTarget: vi.fn(),
    connectionNames: vi.fn(async () => []),
  },
}));

import { initPlansUi } from "./ui";

const flush = () => new Promise((r) => setTimeout(r, 0));

let overlay: HTMLElement;
let pageSays: { text: string; isError?: boolean }[];
let ui: ReturnType<typeof initPlansUi>;
let saved = 0;

beforeEach(() => {
  overlay = document.createElement("div");
  overlay.hidden = true;
  document.body.replaceChildren(overlay);
  pageSays = [];
  saved = 0;
  ui = initPlansUi({
    overlay,
    say: (text, isError) => pageSays.push({ text, isError }),
    isProjectOpen: () => true,
    saveProject: async () => void saved++,
  });
});

const status = () => overlay.querySelector<HTMLElement>(".plans-status .msg")!;
const saveBtn = () => overlay.querySelector<HTMLButtonElement>(".b-save-project")!;

describe("the Import and sync dialog's own message line", () => {
  it("shows what a pane says inside the dialog (the page's line is hidden behind it), and still reports it to the page", async () => {
    ui.open();
    overlay.querySelector<HTMLButtonElement>("[data-tab=sections]")!.click();
    await flush();
    // (the Connections pane has a Name field too: take the Sources form's)
    const name = overlay.querySelector<HTMLInputElement>("[data-pane=sections] [name=name]")!;
    name.value = "My Django App";
    overlay.querySelector<HTMLButtonElement>(".b-save-source")!.click();
    await flush();
    expect(status().textContent).toContain("lowercase letters");
    expect(status().classList.contains("error")).toBe(true);
    expect(pageSays.at(-1)).toMatchObject({ isError: true });
    // and it can be seen: the line is inside the dialog, not under it
    expect(overlay.querySelector(".plans-dialog")!.contains(status())).toBe(true);
  });

  it("is cleared when the dialog closes", async () => {
    ui.open();
    overlay.querySelector<HTMLButtonElement>("[data-tab=sections]")!.click();
    await flush();
    overlay.querySelector<HTMLButtonElement>(".b-save-source")!.click();
    await flush();
    expect(status().textContent).not.toBe("");
    ui.close();
    expect(status().textContent).toBe("");
  });
});

describe("Save Project from the dialog", () => {
  it("appears only while the Project has unsaved changes, and saves it", async () => {
    expect(saveBtn().hidden).toBe(true);
    ui.setDirty(true);
    expect(saveBtn().hidden).toBe(false);
    saveBtn().click();
    await flush();
    expect(saved).toBe(1);
    expect(status().textContent).toBe("Project saved.");
    ui.setDirty(false);
    expect(saveBtn().hidden).toBe(true);
  });

  it("reports a failed save in the dialog", async () => {
    ui = initPlansUi({
      overlay,
      say: () => {},
      isProjectOpen: () => true,
      saveProject: async () => {
        throw new Error("disk full");
      },
    });
    ui.setDirty(true);
    overlay.querySelector<HTMLButtonElement>(".b-save-project")!.click();
    await flush();
    expect(overlay.querySelector(".plans-status .msg")!.textContent).toContain("disk full");
  });
});
