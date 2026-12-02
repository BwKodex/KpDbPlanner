// The Projects opened lately, kept in the webview's local storage so the
// folder does not have to be picked again. Storage can be missing or blocked:
// every access is guarded and the app works without it.

export const MAX_RECENT = 10;
const KEY = "kpdb.recent";

export interface Store {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

const defaultStore = (): Store | null => {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
};

export function loadRecent(store: Store | null = defaultStore()): string[] {
  try {
    const raw = store?.getItem(KEY);
    const list: unknown = raw ? JSON.parse(raw) : [];
    return Array.isArray(list) ? list.filter((p): p is string => typeof p === "string" && p !== "") : [];
  } catch {
    return [];
  }
}

function save(list: string[], store: Store | null) {
  try {
    store?.setItem(KEY, JSON.stringify(list.slice(0, MAX_RECENT)));
  } catch {
    // no storage: nothing is remembered
  }
}

export function addRecent(path: string, store: Store | null = defaultStore()): void {
  save([path, ...loadRecent(store).filter((p) => p !== path)], store);
}

export function removeRecent(path: string, store: Store | null = defaultStore()): void {
  save(loadRecent(store).filter((p) => p !== path), store);
}
