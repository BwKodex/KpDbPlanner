// DOM for the auto-arrange dialog (#50): renders an `ArrangeFlow` into one
// container. All decisions live in `flow.ts`.
import "./arrange.css";
import type { ArrangeFlow, ScopeGroup } from "./flow";

export interface DialogHost {
  flow: ArrangeFlow;
  el: HTMLElement;
  /** The Group the user selected on the canvas, if any. */
  selectedGroup: () => ScopeGroup | null;
  /** Find a Group by Id (for the parent follow-up). */
  groupById: (id: string) => ScopeGroup | null;
  /** Total Tables, shown in the confirmation. */
  tableCount: () => number;
}

function esc(s: string): string {
  return s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
}

export function render(h: DialogHost): void {
  const { flow, el } = h;
  el.hidden = flow.phase === "idle";
  if (flow.phase === "idle") {
    el.innerHTML = "";
    return;
  }
  const scopeText = flow.scope ? `the Group “${esc(flow.scope.label)}” and everything in it` : "the whole Project";
  let body = "";
  if (flow.phase === "confirm") {
    const sel = h.selectedGroup();
    body = `
      <h2>Auto-arrange</h2>
      <p>Place Tables and Groups for <b>${scopeText}</b> using their relationships.
      This rewrites their positions in the active Layout; one Undo restores them.</p>
      ${
        sel
          ? `<fieldset class="arrange-scope">
        <label><input type="radio" name="scope" value="group" ${flow.scope ? "checked" : ""}/> Selected Group: ${esc(sel.label)}</label>
        <label><input type="radio" name="scope" value="all" ${flow.scope ? "" : "checked"}/> Whole Project (${h.tableCount()} Tables)</label>
      </fieldset>`
          : ""
      }
      <label class="arrange-keep"><input type="checkbox" id="arrange-keep" ${flow.keepExisting ? "checked" : ""}/>
        Keep existing placements (only place what has none yet)</label>
      <div class="arrange-buttons">
        <button type="button" data-act="cancel">Cancel</button>
        <button type="button" data-act="confirm" class="primary">Arrange</button>
      </div>`;
  } else if (flow.phase === "running") {
    const p = flow.progress;
    body = `
      <h2>Arranging…</h2>
      <p>${p ? `${p.groups_done} of ${p.groups_total} Groups` : "Starting"}. You can keep working; the result is applied only if nothing changes meanwhile.</p>
      <progress max="${p?.groups_total ?? 1}" value="${p?.groups_done ?? 0}"></progress>
      <div class="arrange-buttons"><button type="button" data-act="cancel">Cancel</button></div>`;
  } else {
    const o = flow.outcome;
    const fu = flow.followUp();
    const msg = flow.error
      ? esc(flow.error)
      : o?.status === "applied"
        ? `Arranged ${o.entries} placement${o.entries === 1 ? "" : "s"}. Undo restores the previous ones.` +
          (o.overlaps.length
            ? ` The Group grew and now overlaps ${o.overlaps.map(esc).join(", ")}; its top-left corner stayed where it was.`
            : "")
        : esc(o?.notice ?? "");
    body = `
      <h2>${o?.status === "applied" ? "Done" : "Not applied"}</h2>
      <p>${msg}</p>
      <div class="arrange-buttons">
        ${flow.canRerun ? `<button type="button" data-act="rerun" class="primary">Run again</button>` : ""}
        ${fu ? `<button type="button" data-act="followup" class="primary">${esc(fu.text)}…</button>` : ""}
        <button type="button" data-act="close">Close</button>
      </div>`;
  }
  el.innerHTML = `<div class="arrange-card" role="dialog" aria-modal="true">${body}</div>`;

  el.querySelectorAll<HTMLButtonElement>("button[data-act]").forEach((b) =>
    b.addEventListener("click", () => {
      switch (b.dataset.act) {
        case "cancel":
          flow.cancel();
          break;
        case "confirm":
          void flow.confirm();
          break;
        case "rerun":
          void flow.rerun();
          break;
        case "close":
          flow.close();
          break;
        case "followup": {
          const fu2 = flow.followUp();
          if (!fu2) break;
          flow.open(fu2.group ? h.groupById(fu2.group) : null);
          break;
        }
      }
    }),
  );
  el.querySelector<HTMLInputElement>("#arrange-keep")?.addEventListener("change", (e) =>
    flow.setKeepExisting((e.target as HTMLInputElement).checked),
  );
  el.querySelectorAll<HTMLInputElement>('input[name="scope"]').forEach((r) =>
    r.addEventListener("change", () => flow.setScope(r.value === "group" ? h.selectedGroup() : null)),
  );
}
