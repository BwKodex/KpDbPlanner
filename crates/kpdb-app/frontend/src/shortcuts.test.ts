import { describe, expect, it } from "vitest";
import { shortcutAction } from "./shortcuts";

const key = (key: string, o: Partial<Parameters<typeof shortcutAction>[0]> = {}) =>
  shortcutAction({ key, ctrlKey: true, metaKey: false, shiftKey: false, targetIsText: false, ...o });

describe("shortcutAction", () => {
  it("maps Ctrl/Cmd+Z to undo, Shift+Z and Y to redo, S to save", () => {
    expect(key("z")).toBe("undo");
    expect(key("z", { ctrlKey: false, metaKey: true })).toBe("undo");
    expect(key("Z", { shiftKey: true })).toBe("redo");
    expect(key("y")).toBe("redo");
    expect(key("s")).toBe("save");
  });

  it("ignores keys without the modifier", () => {
    expect(key("z", { ctrlKey: false })).toBeNull();
  });

  it("leaves undo and redo to a text input while typing, but not save", () => {
    expect(key("z", { targetIsText: true })).toBeNull();
    expect(key("y", { targetIsText: true })).toBeNull();
    expect(key("s", { targetIsText: true })).toBe("save");
  });
});
