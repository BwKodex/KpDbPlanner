import { describe, expect, it } from "vitest";
import { effectiveTheme, loadPreference, nextPreference, savePreference } from "./theme";

describe("theme", () => {
  it("follows the system unless a theme is chosen", () => {
    expect(effectiveTheme("system", true)).toBe("dark");
    expect(effectiveTheme("system", false)).toBe("light");
    expect(effectiveTheme("light", true)).toBe("light");
    expect(effectiveTheme("dark", false)).toBe("dark");
  });

  it("cycles system, light, dark", () => {
    expect(nextPreference("system")).toBe("light");
    expect(nextPreference("light")).toBe("dark");
    expect(nextPreference("dark")).toBe("system");
  });

  it("remembers the choice, and survives broken or missing storage", () => {
    const mem = new Map<string, string>();
    const ok = {
      getItem: (k: string) => mem.get(k) ?? null,
      setItem: (k: string, v: string) => void mem.set(k, v),
    };
    expect(loadPreference(ok)).toBe("system");
    savePreference(ok, "dark");
    expect(loadPreference(ok)).toBe("dark");
    mem.set("kpdb.theme", "garbage");
    expect(loadPreference(ok)).toBe("system");
    const broken = {
      getItem: () => {
        throw new Error("blocked");
      },
      setItem: () => {
        throw new Error("blocked");
      },
    };
    expect(loadPreference(broken)).toBe("system");
    expect(() => savePreference(broken, "light")).not.toThrow();
    expect(loadPreference(undefined)).toBe("system");
  });
});
