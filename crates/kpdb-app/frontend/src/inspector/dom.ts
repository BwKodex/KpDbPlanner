// Small DOM helpers for the inspector forms. Everything is built with
// `textContent` and `value`, never `innerHTML`, so names and comments from
// a Project file cannot inject markup.

type Child = Node | string | null | undefined;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Record<string, string> = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
  for (const c of children) if (c != null) el.append(c);
  return el;
}

export type Commit = (value: string | null) => void;

/** A text input (or textarea) that commits when left; empty means "remove". */
export function textInput(key: string, value: string | null | undefined, commit: Commit, multiline = false): HTMLElement {
  const el = multiline ? h("textarea", { "data-key": key, rows: "3" }) : h("input", { "data-key": key, type: "text" });
  el.value = value ?? "";
  el.addEventListener("change", () => commit(el.value.trim() === "" ? null : el.value));
  return el;
}

export function numberInput(key: string, value: number | null | undefined, commit: Commit): HTMLElement {
  const el = h("input", { "data-key": key, type: "text", inputmode: "numeric", size: "6" });
  el.value = value == null ? "" : String(value);
  el.addEventListener("change", () => commit(el.value.trim() === "" ? null : el.value.trim()));
  return el;
}

export function checkbox(key: string, checked: boolean, commit: (checked: boolean) => void): HTMLInputElement {
  const el = h("input", { "data-key": key, type: "checkbox" });
  el.checked = checked;
  el.addEventListener("change", () => commit(el.checked));
  return el;
}

export function select(
  key: string,
  value: string,
  options: { value: string; label: string }[],
  commit: (value: string) => void,
): HTMLSelectElement {
  const el = h("select", { "data-key": key });
  for (const o of options) el.append(h("option", { value: o.value }, o.label));
  // a value the list does not know (a native type, a missing Table) stays visible
  if (!options.some((o) => o.value === value)) el.append(h("option", { value }, value));
  el.value = value;
  el.addEventListener("change", () => commit(el.value));
  return el;
}

export function labelled(label: string, control: HTMLElement, cls = ""): HTMLElement {
  return h("label", { class: `row ${cls}`.trim() }, h("span", { class: "label" }, label), control);
}

export function button(label: string, action: string, onClick: () => void, cls = ""): HTMLButtonElement {
  const b = h("button", { type: "button", "data-action": action, ...(cls ? { class: cls } : {}) }, label);
  b.addEventListener("click", onClick);
  return b;
}

/** Split a comma-separated list. */
export function splitList(text: string): string[] {
  return text
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
}

export function valueOf(root: ParentNode, key: string): string {
  const el = root.querySelector<HTMLInputElement>(`[data-key="${key}"]`);
  return el ? el.value.trim() : "";
}

export function checkedOf(root: ParentNode, key: string): boolean {
  return root.querySelector<HTMLInputElement>(`[data-key="${key}"]`)?.checked ?? false;
}

/** Preset Group colours, picked to sit with the app's palette and icon. */
export const COLOUR_PRESETS: { name: string; hex: string }[] = [
  { name: "Amber glass", hex: "#f5860a" },
  { name: "Gold", hex: "#ffc063" },
  { name: "Copper", hex: "#b94d00" },
  { name: "Neon blue", hex: "#2f7dff" },
  { name: "Sky", hex: "#7fd6ff" },
  { name: "Teal", hex: "#14b8a6" },
  { name: "Green", hex: "#22c55e" },
  { name: "Purple", hex: "#a855f7" },
  { name: "Rose", hex: "#ec4899" },
  { name: "Red", hex: "#ef4444" },
  { name: "Slate", hex: "#6b7280" },
];

/**
 * A colour field: preset swatches, a "none" swatch, the system picker for any
 * other colour, and the text box (palette names, `#rrggbb` or `hsl()`).
 */
export function colourPicker(key: string, value: string | null | undefined, commit: Commit): HTMLElement {
  const text = textInput(key, value, (v) => {
    mark(v);
    commit(v);
  }) as HTMLInputElement;
  const row = h("div", { class: "swatches" });
  const mark = (v: string | null) => {
    const cur = (v ?? "").trim().toLowerCase();
    for (const b of row.querySelectorAll<HTMLElement>("[data-swatch]")) {
      b.classList.toggle("on", b.dataset.swatch === cur);
    }
  };
  const pick = (v: string | null) => {
    text.value = v ?? "";
    mark(v);
    commit(v);
  };
  const none = h("button", { type: "button", class: "swatch none", "data-swatch": "", title: "No colour (inherit)" });
  none.addEventListener("click", () => pick(null));
  row.append(none);
  for (const c of COLOUR_PRESETS) {
    const b = h("button", { type: "button", class: "swatch", "data-swatch": c.hex, title: c.name });
    b.style.background = c.hex;
    b.addEventListener("click", () => pick(c.hex));
    row.append(b);
  }
  const custom = h("input", { type: "color", class: "swatch-custom", title: "Other colour…" });
  if (/^#[0-9a-f]{6}$/i.test(value ?? "")) custom.value = value!;
  custom.addEventListener("change", () => pick(custom.value));
  row.append(custom);
  mark(value ?? null);
  return h("div", { class: "colour-field" }, row, text);
}
