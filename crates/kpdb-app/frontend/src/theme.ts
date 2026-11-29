// Dark and light themes: follow the system by default, switchable by the user.
import type { ThemeName } from "./generated/ThemeName";

export type ThemePreference = "system" | "light" | "dark";

const KEY = "kpdb.theme";
const ORDER: ThemePreference[] = ["system", "light", "dark"];

export interface KeyValueStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export function effectiveTheme(pref: ThemePreference, systemDark: boolean): ThemeName {
  if (pref === "system") return systemDark ? "dark" : "light";
  return pref;
}

export function nextPreference(pref: ThemePreference): ThemePreference {
  return ORDER[(ORDER.indexOf(pref) + 1) % ORDER.length];
}

// Storage can be missing or throw (private windows, blocked site data).
export function loadPreference(store: KeyValueStore | undefined): ThemePreference {
  try {
    const v = store?.getItem(KEY);
    return ORDER.includes(v as ThemePreference) ? (v as ThemePreference) : "system";
  } catch {
    return "system";
  }
}

export function savePreference(store: KeyValueStore | undefined, pref: ThemePreference): void {
  try {
    store?.setItem(KEY, pref);
  } catch {
    // The choice just is not remembered.
  }
}
