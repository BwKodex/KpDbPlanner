import { describe, expect, it } from "vitest";
import type { PlanRow } from "../generated/PlanRow";
import { PlanModel } from "./model";

const row = (index: number, o: Partial<PlanRow>): PlanRow => ({
  index,
  selectable: true,
  side: "project",
  change: "add_object",
  id: `t${index}`,
  object_kind: "table",
  group: null,
  summary: `add table t${index}`,
  ...o,
});

/** 5,000 tables over 20 schema Groups, a few of them views, plus the Groups. */
function synthetic(): PlanRow[] {
  const rows: PlanRow[] = [];
  for (let g = 0; g < 20; g++) {
    rows.push(row(rows.length, { change: "add_group", object_kind: "group", id: `s${g}`, summary: `add group s${g}` }));
  }
  // one nested Group
  rows.push(row(rows.length, { change: "add_group", object_kind: "group", id: "s03_sub", group: "s3" }));
  for (let i = 0; i < 5000; i++) {
    rows.push(
      row(rows.length, {
        id: `t${i}`,
        summary: `add table t${i}`,
        object_kind: i % 10 === 0 ? "view" : "table",
        group: i % 250 === 0 ? "s03_sub" : `s${String(i % 20).padStart(2, "0").replace(/^0/, "")}`,
      }),
    );
  }
  return rows;
}

describe("PlanModel", () => {
  it("filters by Group, including the Groups inside it", () => {
    const m = new PlanModel(synthetic());
    m.setFilter({ group: "s3", kind: null, text: "" });
    const v = m.visible();
    // 250 tables of s3 (the ones at i % 20 == 3) + the sub-Group's tables + the sub-Group row
    expect(v.filter((r) => r.object_kind !== "group").every((r) => r.group === "s3" || r.group === "s03_sub")).toBe(true);
    expect(v.some((r) => r.id === "s03_sub")).toBe(true);
  });

  it("filters by Object kind and by text", () => {
    const m = new PlanModel(synthetic());
    m.setFilter({ group: null, kind: "view", text: "" });
    expect(m.visible()).toHaveLength(500);
    m.setFilter({ group: null, kind: null, text: "t4999" });
    expect(m.visible().map((r) => r.id)).toEqual(["t4999"]);
  });

  it("bulk-accepts and bulk-rejects what the filter shows, and only that", () => {
    const m = new PlanModel(synthetic());
    expect(m.excludedList()).toEqual([]);
    m.setFilter({ group: null, kind: "view", text: "" });
    m.rejectVisible();
    expect(m.excludedList()).toHaveLength(500);
    expect(m.counts().accepted).toBe(m.counts().total - 500);
    m.setFilter({ group: null, kind: null, text: "" });
    m.acceptVisible();
    expect(m.excludedList()).toEqual([]);
  });

  it("combines Group and kind and never excludes rows that cannot be left out", () => {
    const rows = [row(0, { id: "a", group: "g" }), row(1, { id: "b", group: "g", selectable: false, side: "code", change: "code_edit" })];
    const m = new PlanModel(rows);
    m.setFilter({ group: "g", kind: "table", text: "" });
    m.rejectVisible();
    expect(m.excludedList()).toEqual([0]);
    expect(m.isAccepted(rows[1])).toBe(true);
  });

  it("toggles one row", () => {
    const m = new PlanModel([row(0, {}), row(1, {})]);
    m.toggle(1);
    expect(m.excludedList()).toEqual([1]);
    m.toggle(1);
    expect(m.excludedList()).toEqual([]);
  });

  it("stays responsive at 5,000 tables: filtering and bulk-accepting take milliseconds", () => {
    const m = new PlanModel(synthetic());
    const t = performance.now();
    for (let g = 0; g < 20; g++) {
      m.setFilter({ group: `s${g}`, kind: "table", text: "" });
      m.rejectVisible();
    }
    m.setFilter({ group: null, kind: null, text: "" });
    m.acceptVisible();
    const ms = performance.now() - t;
    expect(m.excludedList()).toEqual([]);
    expect(ms).toBeLessThan(1000); // generous: measured in single-digit ms
  });
});
