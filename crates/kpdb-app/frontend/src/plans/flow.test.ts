import { describe, expect, it, vi } from "vitest";
import type { ApplyResult } from "../generated/ApplyResult";
import type { JobEvent } from "../generated/JobEvent";
import type { PlanRequest } from "../generated/PlanRequest";
import type { PlanView } from "../generated/PlanView";
import { PlanFlow, type FlowState, type PlansApi } from "./flow";

const req = (o: Partial<PlanRequest> = {}): PlanRequest => ({
  kind: "import",
  name: "legacy",
  path: null,
  allow_delete: false,
  run_code: null,
  confirmed_run_code: false,
  python: null,
  batch_size: null,
  ...o,
});

const view = (o: Partial<PlanView> = {}): PlanView => ({
  plan_id: 1,
  kind: "import",
  name: "legacy",
  dialect: "postgresql",
  rows: [],
  renames: [],
  conflicts: [],
  diagnostics: [],
  partial_apply: true,
  ran_project_code: false,
  ...o,
});

const conflict = (key: string) => ({
  key,
  id: "customer",
  element: "field",
  attr: "length",
  base: "10",
  project: "20",
  source: "30",
  message: `${key} differs`,
});

function fake(views: PlanView[] = [view()]) {
  let onProgress: (e: JobEvent) => void = () => {};
  const queue = [...views];
  const api: PlansApi = {
    planStart: vi.fn(async () => 7),
    jobCancel: vi.fn(async () => {}),
    jobStatus: vi.fn(async () => ({ job: 7, state: "done", done: 0, total: 0, message: "", plan_id: 1, errors: [] })),
    planView: vi.fn(async () => queue[0]),
    planDecide: vi.fn(async () => {
      if (queue.length > 1) queue.shift();
      return queue[0];
    }),
    planApply: vi.fn(
      async () =>
        ({
          event: { revision: 1, changed_ids: [], reset: true, status: {} },
          written: ["kpdb.toml"],
          restore: { dir: "/data/restore/x", files: ["kpdb.toml"], absent: [], created_unix: 1, message: "saved. Use git to revert." },
          message: "Applied the Plan. Use git to revert.",
          diagnostics: [],
        }) as unknown as ApplyResult,
    ),
    runCodeWarning: vi.fn(async (kind: string) => ({ kind, warning: "this runs project code" })),
    onProgress: async (fn) => {
      onProgress = fn;
      return () => {};
    },
  };
  const ev = (state: string, done = 0, total = 0, message = ""): JobEvent => ({ job: 7, state, done, total, message });
  return { api, emit: (e: JobEvent) => onProgress(e), ev };
}

describe("PlanFlow", () => {
  it("runs in the background, shows progress and then the Plan", async () => {
    const { api, emit, ev } = fake();
    const states: string[] = [];
    const flow = new PlanFlow(api, (s) => states.push(s.kind));
    await flow.start(req());
    expect(flow.state.kind).toBe("running");
    emit(ev("running", 5, 20, "read 5/20"));
    expect(flow.state).toMatchObject({ kind: "running", done: 5, total: 20 });
    await emit(ev("done"));
    await flow.settled();
    expect(flow.state.kind).toBe("reviewing");
    expect(states).toContain("running");
  });

  it("cancel asks the core to stop and ends with nothing to apply", async () => {
    const { api, emit, ev } = fake();
    const flow = new PlanFlow(api, () => {});
    await flow.start(req());
    await flow.cancel();
    expect(api.jobCancel).toHaveBeenCalledWith(7);
    await emit(ev("cancelled"));
    await flow.settled();
    expect(flow.state.kind).toBe("cancelled");
    await expect(flow.apply()).rejects.toThrow();
    expect(api.planApply).not.toHaveBeenCalled();
  });

  it("asks for confirmation before an opt-in path that runs project code, and never starts without it", async () => {
    const { api } = fake();
    const flow = new PlanFlow(api, () => {});
    await flow.start(req({ run_code: "sqlmigrate" }));
    expect(flow.state).toMatchObject({ kind: "confirm_run_code", warning: "this runs project code" });
    expect(api.planStart).not.toHaveBeenCalled();
    await flow.confirmRunCode();
    expect(api.planStart).toHaveBeenCalledWith(expect.objectContaining({ run_code: "sqlmigrate", confirmed_run_code: true }));
    // declining backs out
    const again = new PlanFlow(api, () => {});
    await again.start(req({ run_code: "ef_tools" }));
    again.declineRunCode();
    expect(again.state.kind).toBe("idle");
  });

  it("asks renames first, then conflicts one at a time, re-planning after each answer", async () => {
    const rename = { id: "customer", from: "sales.customer", to: "sales.client", to_schema: "sales", to_name: "client", similarity: 80 };
    const { api, emit, ev } = fake([
      view({ renames: [rename], conflicts: [conflict("a"), conflict("b")] }),
      view({ conflicts: [conflict("a"), conflict("b")] }),
      view({ conflicts: [conflict("b")] }),
      view({}),
    ]);
    const flow = new PlanFlow(api, () => {});
    await flow.start(req());
    await emit(ev("done"));
    await flow.settled();
    expect(flow.question()).toMatchObject({ kind: "rename", rename: { id: "customer" } });

    await flow.answerRename(true);
    expect(api.planDecide).toHaveBeenLastCalledWith({
      renames: [{ id: "customer", schema: "sales", name: "client" }],
      resolutions: [],
    });
    expect(flow.question()).toMatchObject({ kind: "conflict", conflict: { key: "a" } });

    await flow.resolve("a", "source");
    expect(api.planDecide).toHaveBeenLastCalledWith({ renames: [], resolutions: [{ key: "a", side: "source" }] });
    expect(flow.question()).toMatchObject({ kind: "conflict", conflict: { key: "b" } });
    await flow.resolve("b", "project");
    expect(flow.question()).toBeNull();
  });

  it("applies the accepted rows and reports the restore point and the git advice", async () => {
    const rows = [0, 1, 2].map((i) => ({
      index: i,
      selectable: true,
      side: "project",
      change: "add_object",
      id: `t${i}`,
      object_kind: "table",
      group: i === 2 ? "hr" : "sales",
      summary: "",
    }));
    const { api, emit, ev } = fake([view({ rows })]);
    const flow = new PlanFlow(api, () => {});
    await flow.start(req());
    await emit(ev("done"));
    await flow.settled();
    if (flow.state.kind !== "reviewing") throw new Error("not reviewing");
    flow.state.model.setFilter({ group: "hr", kind: null, text: "" });
    flow.state.model.rejectVisible();
    await flow.apply();
    expect(api.planApply).toHaveBeenCalledWith({ excluded: [2] });
    const after = flow.state as FlowState;
    expect(after).toMatchObject({ kind: "applied" });
    if (after.kind === "applied") {
      expect(after.result.message).toContain("git");
    }
  });

  it("a failed job shows its diagnostics", async () => {
    const { api, emit, ev } = fake();
    (api.jobStatus as ReturnType<typeof vi.fn>).mockResolvedValueOnce({
      job: 7,
      state: "failed",
      done: 0,
      total: 0,
      message: "failed",
      plan_id: null,
      errors: [{ severity: "error", code: "KP1250", message: "cannot connect", file: null, line: null, id_path: null }],
    });
    const flow = new PlanFlow(api, () => {});
    await flow.start(req());
    await emit(ev("failed"));
    await flow.settled();
    expect(flow.state).toMatchObject({ kind: "failed" });
    if (flow.state.kind === "failed") expect(flow.state.errors[0].message).toBe("cannot connect");
  });
});
