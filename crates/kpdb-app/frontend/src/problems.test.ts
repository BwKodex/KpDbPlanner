// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { knownIds, objectIdOf, renderProblems } from "./problems";
import type { DiagnosticDto } from "./generated/DiagnosticDto";
import type { ProjectSummary } from "./generated/ProjectSummary";

const diag = (o: Partial<DiagnosticDto>): DiagnosticDto => ({
  severity: "error",
  code: "KP0100",
  message: "something is wrong",
  file: "kpdb.toml",
  line: 12,
  id_path: null,
  ...o,
});

const summary = {
  groups: [{ id: "sales", display_name: "Sales", children: [{ id: "billing", display_name: "Billing", children: [] }] }],
  objects: [{ id: "order", kind: "table" }],
} as unknown as ProjectSummary;

describe("objectIdOf", () => {
  const ids = knownIds(summary);
  it("finds the Object or Group a Diagnostic points at, from its Id path", () => {
    expect(objectIdOf(diag({ id_path: "order" }), ids)).toBe("order");
    expect(objectIdOf(diag({ id_path: "order.fk_customer" }), ids)).toBe("order");
    expect(objectIdOf(diag({ id_path: "billing" }), ids)).toBe("billing");
  });
  it("gives null when there is no Id path or it names nothing known", () => {
    expect(objectIdOf(diag({ id_path: null }), ids)).toBeNull();
    expect(objectIdOf(diag({ id_path: "ghost.x" }), ids)).toBeNull();
  });
});

describe("renderProblems", () => {
  it("lists severity, code, message, file and line, errors first", () => {
    const root = document.createElement("div");
    renderProblems(root, [diag({ severity: "warning", code: "KP0200", message: "w" }), diag({ message: "e" })], knownIds(summary), () => {});
    const rows = [...root.querySelectorAll("li")];
    expect(rows).toHaveLength(2);
    expect(rows[0].textContent).toContain("error");
    expect(rows[0].textContent).toContain("KP0100");
    expect(rows[0].textContent).toContain("kpdb.toml:12");
    expect(rows[1].textContent).toContain("warning");
    expect(rows[1].textContent).toContain("KP0200");
  });

  it("navigates to the Object when a row with an Id path is clicked", () => {
    const root = document.createElement("div");
    const go = vi.fn();
    renderProblems(root, [diag({ id_path: "order.id" }), diag({ message: "no object" })], knownIds(summary), go);
    const rows = root.querySelectorAll<HTMLElement>("li");
    rows[0].click();
    expect(go).toHaveBeenCalledWith("order");
    rows[1].click();
    expect(go).toHaveBeenCalledOnce(); // a row without an Object is not a link
  });

  it("says so when there are no problems and escapes messages", () => {
    const root = document.createElement("div");
    renderProblems(root, [], knownIds(summary), () => {});
    expect(root.textContent).toContain("No problems");
    renderProblems(root, [diag({ message: "<img src=x onerror=alert(1)>" })], knownIds(summary), () => {});
    expect(root.querySelector("img")).toBeNull();
  });
});
