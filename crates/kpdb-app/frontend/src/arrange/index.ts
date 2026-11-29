// Wires the auto-arrange button and dialog (#50); main.ts only calls this.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { ArrangeProgress } from "../generated/ArrangeProgress";
import type { ArrangeOutcome } from "../generated/ArrangeOutcome";
import type { Scene } from "../generated/Scene";
import { render } from "./dialog";
import { ArrangeFlow, type ArrangeApi, type ScopeGroup } from "./flow";

/** Event name; must match `ARRANGE_PROGRESS` in shell.rs. */
export const ARRANGE_PROGRESS = "arrange-progress";

export const arrangeApi: ArrangeApi = {
  arrange: (request) => invoke<ArrangeOutcome>("arrange", { request }),
  cancel: () => invoke<void>("cancel_arrange"),
  onProgress: (fn) => listen<ArrangeProgress>(ARRANGE_PROGRESS, (e) => fn(e.payload)),
};

export function initArrange(opts: {
  button: HTMLElement;
  dialog: HTMLElement;
  scene: () => Scene | null;
  selectedId: () => string | null;
}) {
  const group = (id: string | null): ScopeGroup | null => {
    const n = id ? opts.scene()?.nodes.find((x) => x.id === id) : undefined;
    return n && n.kind === "group" ? { id: n.id, label: n.label } : null;
  };
  const host = {
    flow: undefined as unknown as ArrangeFlow,
    el: opts.dialog,
    selectedGroup: () => group(opts.selectedId()),
    groupById: (id: string) => group(id),
    tableCount: () => opts.scene()?.nodes.filter((n) => n.kind === "table").length ?? 0,
  };
  host.flow = new ArrangeFlow(arrangeApi, () => render(host));
  void host.flow.listen();
  opts.button.addEventListener("click", () => host.flow.open(host.selectedGroup()));
  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape") host.flow.cancel();
  });
  return host.flow;
}
