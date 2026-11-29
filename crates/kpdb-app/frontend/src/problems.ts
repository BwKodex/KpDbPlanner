// The problems panel: every Diagnostic of the Project with severity, code,
// message, file and line. A row whose Id path names an Object or Group
// navigates to it. The list is rendered with DOM text nodes only, so a
// message from a hostile file cannot inject markup.
import type { DiagnosticDto } from "./generated/DiagnosticDto";
import type { GroupNode } from "./generated/GroupNode";
import type { ProjectSummary } from "./generated/ProjectSummary";

/** The Ids of every Object and Group in the Project. */
export function knownIds(summary: ProjectSummary | null): Set<string> {
  const ids = new Set<string>();
  if (!summary) return ids;
  const walk = (groups: GroupNode[]) =>
    groups.forEach((g) => {
      ids.add(g.id);
      walk(g.children);
    });
  walk(summary.groups);
  summary.objects.forEach((o) => ids.add(o.id));
  return ids;
}

/** The Object or Group a Diagnostic is about (`table.field` is about `table`). */
export function objectIdOf(d: DiagnosticDto, ids: Set<string>): string | null {
  const first = d.id_path?.split(".")[0];
  return first && ids.has(first) ? first : null;
}

export function renderProblems(
  root: HTMLElement,
  diagnostics: DiagnosticDto[],
  ids: Set<string>,
  navigate: (id: string) => void,
): void {
  root.replaceChildren();
  if (diagnostics.length === 0) {
    const p = document.createElement("p");
    p.className = "muted";
    p.textContent = "No problems.";
    root.append(p);
    return;
  }
  // errors before warnings; the core's order within each
  const sorted = [...diagnostics].sort((a, b) => Number(b.severity === "error") - Number(a.severity === "error"));
  const ul = document.createElement("ul");
  ul.className = "problem-list";
  for (const d of sorted) {
    const li = document.createElement("li");
    li.className = `problem ${d.severity}`;
    const target = objectIdOf(d, ids);
    const cell = (cls: string, text: string) => {
      const s = document.createElement("span");
      s.className = cls;
      s.textContent = text;
      return s;
    };
    li.append(cell("sev", d.severity), cell("code", d.code), cell("msg", d.message));
    if (d.file) li.append(cell("where", d.line ? `${d.file}:${d.line}` : d.file));
    if (target) {
      li.classList.add("link");
      li.tabIndex = 0;
      li.title = `Go to ${target}`;
      li.addEventListener("click", () => navigate(target));
      li.addEventListener("keydown", (e) => {
        if (e.key === "Enter") navigate(target);
      });
    }
    ul.append(li);
  }
  root.append(ul);
}
