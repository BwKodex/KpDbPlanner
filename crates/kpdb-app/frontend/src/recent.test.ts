import { beforeEach, describe, expect, it } from "vitest";
import { addRecent, loadRecent, MAX_RECENT, removeRecent, type Store } from "./recent";

let data: Record<string, string>;
const store: Store = {
  getItem: (k) => data[k] ?? null,
  setItem: (k, v) => void (data[k] = v),
};
beforeEach(() => (data = {}));

describe("recent projects", () => {
  it("starts empty", () => expect(loadRecent(store)).toEqual([]));
  it("lists the latest first and moves a reopened Project to the top, without duplicates", () => {
    addRecent("/a", store);
    addRecent("/b", store);
    addRecent("/a", store);
    expect(loadRecent(store)).toEqual(["/a", "/b"]);
  });
  it("keeps only the most recent few", () => {
    for (let i = 0; i < MAX_RECENT + 5; i++) addRecent(`/p${i}`, store);
    const list = loadRecent(store);
    expect(list).toHaveLength(MAX_RECENT);
    expect(list[0]).toBe(`/p${MAX_RECENT + 4}`);
  });
  it("forgets a path", () => {
    addRecent("/a", store);
    addRecent("/b", store);
    removeRecent("/a", store);
    expect(loadRecent(store)).toEqual(["/b"]);
  });
  it("survives broken stored data and a store that throws", () => {
    data["kpdb.recent"] = "{not json";
    expect(loadRecent(store)).toEqual([]);
    data["kpdb.recent"] = '[1,"/ok",null]';
    expect(loadRecent(store)).toEqual(["/ok"]);
    const bad: Store = { getItem: () => { throw new Error("blocked"); }, setItem: () => { throw new Error("blocked"); } };
    expect(loadRecent(bad)).toEqual([]);
    expect(() => addRecent("/x", bad)).not.toThrow();
  });
});
