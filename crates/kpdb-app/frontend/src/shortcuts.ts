// Keyboard shortcuts for undo, redo and save. Undo and redo are the
// Project's (the command layer's) except while typing in a text field,
// where the field's own text undo wins: an edit is committed when the field
// is left, so the typed text is not in the Project's history yet.

export type ShortcutAction = "undo" | "redo" | "save";

export interface KeyInfo {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  /** The key press happened in a text input, textarea or editable element. */
  targetIsText: boolean;
}

export function shortcutAction(e: KeyInfo): ShortcutAction | null {
  if (!(e.ctrlKey || e.metaKey)) return null;
  const k = e.key.toLowerCase();
  if (k === "s") return "save";
  if (e.targetIsText) return null;
  if (k === "z") return e.shiftKey ? "redo" : "undo";
  if (k === "y") return "redo";
  return null;
}

export function isTextTarget(t: EventTarget | null): boolean {
  const el = t as HTMLElement | null;
  if (!el || !el.tagName) return false;
  if (el.isContentEditable) return true;
  if (el.tagName === "TEXTAREA") return true;
  if (el.tagName !== "INPUT") return false;
  const type = (el as HTMLInputElement).type;
  return !["checkbox", "radio", "button", "submit"].includes(type);
}
