// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import type { PlanRow } from "../generated/PlanRow";
import type { PlanView } from "../generated/PlanView";
import { PlanFlow } from "./flow";
import { PlanPanel } from "./panel";
import type { JobEvent } from "../generated/JobEvent";

const rows = (n: number): PlanRow[] =>
  Array.from({ length: n }, (_, i) => ({
    index: i,
    selectable: true,
    side: "project",
    change: "add_object",
    id: `t${i}`,
    object_kind: i % 2 ? "view" : "table",
    group: `s${i % 10}`,
    summary: `add table t${i}`,
  }));

const view = (o: Partial<PlanView> = {}): PlanView => ({
  plan_id: 1,
  kind: "import",
  name: "legacy",
  dialect: "postgresql",
  rows: rows(5000),
  renames: [],
  conflicts: [],
  diagnostics: [],
  partial_apply: true,
  ran_project_code: false,
  ...o,
});

function setup(v: PlanView = view()) {
  let emit: (e: JobEvent) => void = () => {};
  const api = {
    planStart: vi.fn(async () => 1),
    jobCancel: vi.fn(async () => {}),
    jobStatus: vi.fn(),
    planView: vi.fn(async () => v),
    planDecide: vi.fn(async () => v),
    planApply: vi.fn(async () => ({
      event: {},
      written: [],
      restore: { dir: "/data/restore/p/1", files: [], absent: [], created_unix: 0, message: "" },
      message: "Applied the Plan. Revert with git if needed.",
      diagnostics: [],
    })),
    runCodeWarning: vi.fn(async (kind: string) => ({ kind, warning: "WARNING: this runs project code" })),
    onProgress: async (fn: (e: JobEvent) => void) => {
      emit = fn;
      return () => {};
    },
  };
  const host = document.createElement("div");
  document.body.appendChild(host);
  const panel = new PlanPanel(host, api as never, { say: () => {} });
  const flow = panel.flow as PlanFlow;
  return { host, api, panel, flow, emit: (e: JobEvent) => emit(e) };
}

const reviewing = async (s: ReturnType<typeof setup>) => {
  await s.flow.start({
    kind: "import",
    name: "legacy",
    path: null,
    allow_delete: false,
    run_code: null,
    confirmed_run_code: false,
    python: null,
    batch_size: null,
  });
  s.emit({ job: 1, state: "done", done: 0, total: 0, message: "" });
  await s.flow.settled();
};

describe("PlanPanel", () => {
  it("shows a 5,000-row Plan through a virtual list", async () => {
    const s = setup();
    await reviewing(s);
    expect(s.host.querySelectorAll(".vrow").length).toBeLessThan(80);
    expect(s.host.textContent).toContain("5000 of 5000");
  });

  it("filters by Group and kind and bulk-leaves-out what is shown", async () => {
    const s = setup();
    await reviewing(s);
    const group = s.host.querySelector<HTMLSelectElement>(".f-group")!;
    group.value = "s3";
    group.dispatchEvent(new Event("change"));
    const kind = s.host.querySelector<HTMLSelectElement>(".f-kind")!;
    kind.value = "view";
    kind.dispatchEvent(new Event("change"));
    // t3, t13, ..., t4993: 500 views in s3? i % 10 == 3 and odd => all 500
    expect(s.host.textContent).toContain("500 shown");
    s.host.querySelector<HTMLButtonElement>(".b-reject")!.click();
    expect(s.host.textContent).toContain("4500 of 5000");
    await (s.host.querySelector<HTMLButtonElement>(".b-apply")!.click(), s.flow.settled());
    await Promise.resolve();
    expect(s.api.planApply).toHaveBeenCalled();
    const sel = (s.api.planApply.mock.calls[0] as unknown[])[0] as { excluded: number[] };
    expect(sel.excluded).toHaveLength(500);
  });

  it("asks a conflict with both values and settles it from the buttons", async () => {
    const s = setup(
      view({
        rows: rows(3),
        conflicts: [{ key: "customer/name/length", id: "customer", element: "field", attr: "length", base: "10", project: "20", source: "30", message: "length differs" }],
      }),
    );
    await reviewing(s);
    const q = s.host.querySelector(".question")!;
    expect(q.textContent).toContain("20");
    expect(q.textContent).toContain("30");
    s.host.querySelector<HTMLButtonElement>(".q-source")!.click();
    expect(s.api.planDecide).toHaveBeenCalledWith({ renames: [], resolutions: [{ key: "customer/name/length", side: "source" }] });
  });

  it("will not run project code until the warning is shown and the box is ticked", async () => {
    const s = setup();
    await s.flow.start({
      kind: "import",
      name: "dj",
      path: null,
      allow_delete: false,
      run_code: "sqlmigrate",
      confirmed_run_code: false,
      python: null,
      batch_size: null,
    });
    expect(s.host.textContent).toContain("WARNING: this runs project code");
    const go = s.host.querySelector<HTMLButtonElement>(".b-run-code")!;
    expect(go.disabled).toBe(true);
    expect(s.api.planStart).not.toHaveBeenCalled();
    const box = s.host.querySelector<HTMLInputElement>(".c-understand")!;
    box.checked = true;
    box.dispatchEvent(new Event("change"));
    expect(go.disabled).toBe(false);
    go.click();
    expect(s.api.planStart).toHaveBeenCalledWith(expect.objectContaining({ confirmed_run_code: true }));
  });

  it("shows progress with a Cancel button while a job runs", async () => {
    const s = setup();
    await s.flow.start({
      kind: "import",
      name: "app",
      path: null,
      allow_delete: false,
      run_code: null,
      confirmed_run_code: false,
      python: null,
      batch_size: null,
    });
    s.emit({ job: 1, state: "running", done: 30, total: 120, message: "read 30/120" });
    expect(s.host.querySelector<HTMLProgressElement>("progress")!.value).toBe(30);
    expect(s.host.textContent).toContain("read 30/120");
    s.host.querySelector<HTMLButtonElement>(".b-cancel")!.click();
    expect(s.api.jobCancel).toHaveBeenCalledWith(1);
    s.emit({ job: 1, state: "cancelled", done: 0, total: 0, message: "" });
    await s.flow.settled();
    expect(s.host.textContent).toContain("nothing was changed");
  });

  it("tells the user where the restore point is and to use git, after applying", async () => {
    const s = setup(view({ rows: rows(3) }));
    await reviewing(s);
    s.host.querySelector<HTMLButtonElement>(".b-apply")!.click();
    await new Promise((r) => setTimeout(r, 0));
    expect(s.host.textContent).toContain("/data/restore/p/1");
    expect(s.host.textContent).toContain("git");
  });
});
