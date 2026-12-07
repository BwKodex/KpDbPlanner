// @vitest-environment jsdom
import html from "../index.html?raw";
import { beforeEach, describe, expect, it } from "vitest";
import { initToolbar, problemsButton, setIcon, setTip, showProblems, storageButton, themeButton } from "./toolbar";

const toolbar = () => document.getElementById("toolbar")!;

beforeEach(() => {
  document.body.innerHTML = html.slice(html.indexOf("<body>") + 6, html.indexOf("<script"));
  initToolbar(document);
});

describe("the toolbar", () => {
  it("gives every button an icon, a tooltip and an accessible name (no empty buttons)", () => {
    const controls = [...toolbar().querySelectorAll<HTMLElement>("button")];
    expect(controls.length).toBeGreaterThanOrEqual(15);
    for (const c of controls) {
      expect(c.querySelector("svg.ico"), `${c.id} has an icon`).not.toBeNull();
      expect(c.dataset.tip, `${c.id} has a tooltip`).toBeTruthy();
      expect(c.getAttribute("aria-label"), `${c.id} has an accessible name`).toBe(c.dataset.tip);
      expect(c.textContent?.trim() ?? "", `${c.id} shows no stray text`).toBe("");
    }
  });

  it("groups the buttons logically, with the New Project button first, left of Open Project", () => {
    const groups = [...toolbar().querySelectorAll(".tb-group")].map((g) => ({
      name: g.getAttribute("aria-label"),
      ids: [...g.querySelectorAll("button, label.switch")].map((b) => b.id),
    }));
    expect(groups[0]).toEqual({ name: "Project", ids: ["new-project", "open", "recent", "storage", "save-skill"] });
    expect(groups.map((g) => g.name)).toEqual(["Project", "Edit", "View", "Add and arrange", "Tools", "Status and appearance"]);
    expect(groups[1].ids).toEqual(["undo", "redo", "save", "autosave-label"]);
    expect(groups[4].ids).toEqual(["plans-open", "export-dbml", "print", "terminal-toggle"]);
  });

  it("shows Autosave as a text label followed by an on/off slider", () => {
    const label = document.getElementById("autosave-label")!;
    const parts = [...label.children].map((c) => c.className || c.tagName.toLowerCase());
    expect(parts).toEqual(["switch-text", "input", "switch-track"]);
    expect(label.querySelector(".switch-text")!.textContent).toBe("Autosave");
    const box = label.querySelector("input")!;
    expect([box.type, box.getAttribute("role")]).toEqual(["checkbox", "switch"]);
    expect(label.dataset.tip).toMatch(/^Autosave/);
    expect(label.querySelector("svg")).toBeNull();
  });

  it("keeps the ids the rest of the app looks up", () => {
    for (const id of ["open", "undo", "redo", "save", "autosave", "dirty", "fit", "view-toggle", "add-table", "add-group", "arrange", "plans-open", "print", "terminal-toggle", "problems", "theme", "title"]) {
      expect(document.getElementById(id), id).not.toBeNull();
    }
  });
});

describe("icons and tips", () => {
  it("setIcon replaces the icon and keeps other content", () => {
    const save = document.getElementById("save")!;
    setIcon(save, "undo");
    expect(save.querySelectorAll("svg.ico").length).toBe(1);
    expect(save.querySelector("#dirty")).not.toBeNull();
    expect(save.dataset.icon).toBe("undo");
  });
  it("setTip sets the tooltip and the accessible name together", () => {
    const b = document.createElement("button");
    setTip(b, "Hello");
    expect([b.dataset.tip, b.getAttribute("aria-label")]).toEqual(["Hello", "Hello"]);
  });
});

describe("theme button", () => {
  it("shows the current choice and what a click does next", () => {
    expect(themeButton("system", "light")).toEqual({ icon: "theme-system", tip: "Theme: follow the system (click for light)" });
    expect(themeButton("dark", "system")).toEqual({ icon: "theme-dark", tip: "Theme: dark (click for follow the system)" });
  });
});

describe("storage button", () => {
  it("shows how the Project is stored and says what a click does", () => {
    expect(storageButton("single")).toMatchObject({ icon: "storage-single", disabled: false });
    expect(storageButton("single").tip).toContain("split");
    expect(storageButton("split")).toMatchObject({ icon: "storage-split", disabled: false });
    expect(storageButton("split").tip).toContain("one file");
    expect(storageButton(null).disabled).toBe(true);
  });
});

describe("problems button", () => {
  it("is disabled and says so when no Project is open, instead of looking like an empty button", () => {
    const b = document.getElementById("problems") as HTMLButtonElement;
    showProblems(b, null);
    expect(b.disabled).toBe(true);
    expect(b.dataset.tip).toBe("Problems (no Project open)");
    expect(b.querySelector("svg.ico")).not.toBeNull();
  });
  it("shows the worse level and the counts as badges", () => {
    const b = document.getElementById("problems") as HTMLButtonElement;
    showProblems(b, { errors: 1, warnings: 2 });
    expect(b.disabled).toBe(false);
    expect(b.dataset.state).toBe("error");
    expect(b.querySelector<HTMLElement>(".badge.err")).toMatchObject({ textContent: "1", hidden: false });
    expect(b.querySelector<HTMLElement>(".badge.warn")).toMatchObject({ textContent: "2", hidden: false });
    expect(b.dataset.tip).toBe("Problems: 1 error, 2 warnings");
    showProblems(b, { errors: 0, warnings: 0 });
    expect(b.dataset.state).toBe("none");
    expect(b.querySelector<HTMLElement>(".badge.err")!.hidden).toBe(true);
    expect(problemsButton({ errors: 0, warnings: 3 }).state).toBe("warning");
  });
});
