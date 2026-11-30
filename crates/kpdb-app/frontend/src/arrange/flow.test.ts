import { describe, expect, it } from "vitest";
import type { ArrangeOutcome } from "../generated/ArrangeOutcome";
import type { ArrangeRequest } from "../generated/ArrangeRequest";
import type { ArrangeProgress } from "../generated/ArrangeProgress";
import { ArrangeFlow, type ArrangeApi } from "./flow";

const applied: ArrangeOutcome = {
  status: "applied",
  entries: 12,
  event: null,
  notice: null,
  overlaps: [],
  parent: null,
};

/** An api whose `arrange` resolves when the test says so. */
function fakeApi() {
  const calls: string[] = [];
  const requests: ArrangeRequest[] = [];
  let finish: (o: ArrangeOutcome) => void = () => {};
  let progress: (p: ArrangeProgress) => void = () => {};
  const api: ArrangeApi = {
    arrange(req) {
      calls.push("arrange");
      requests.push(req);
      return new Promise((res) => (finish = res));
    },
    async cancel() {
      calls.push("cancel");
    },
    async onProgress(fn) {
      progress = fn;
      return () => {};
    },
  };
  return { api, calls, requests, finish: (o: ArrangeOutcome) => finish(o), progress: (p: ArrangeProgress) => progress(p) };
}

const group = { id: "g00", label: "Sales" };

describe("ArrangeFlow", () => {
  it("asks first: nothing runs until confirmed, and cancelling the dialog calls nothing", () => {
    const f = fakeApi();
    const flow = new ArrangeFlow(f.api, () => {});
    flow.open(group);
    expect(flow.phase).toBe("confirm");
    expect(flow.scope?.id).toBe("g00");
    flow.cancel();
    expect(flow.phase).toBe("idle");
    expect(f.calls).toEqual([]);
  });

  it("runs the confirmed request with keep-existing, shows progress, then the result", async () => {
    const f = fakeApi();
    const flow = new ArrangeFlow(f.api, () => {});
    await flow.listen();
    flow.open(null);
    flow.setKeepExisting(true);
    const done = flow.confirm();
    expect(flow.phase).toBe("running");
    expect(f.requests).toEqual([{ group: null, keep_existing: true }]);
    f.progress({ groups_done: 3, groups_total: 10 });
    expect(flow.progress).toEqual({ groups_done: 3, groups_total: 10 });
    f.finish(applied);
    await done;
    expect(flow.phase).toBe("done");
    expect(flow.outcome?.entries).toBe(12);
  });

  it("cancel while running asks the core to stop", async () => {
    const f = fakeApi();
    const flow = new ArrangeFlow(f.api, () => {});
    flow.open(group);
    const done = flow.confirm();
    flow.cancel();
    expect(f.calls).toEqual(["arrange", "cancel"]);
    f.finish({ ...applied, status: "cancelled", entries: 0, notice: "cancelled" });
    await done;
    expect(flow.outcome?.status).toBe("cancelled");
  });

  it("a stale result offers a re-run of the same request", async () => {
    const f = fakeApi();
    const flow = new ArrangeFlow(f.api, () => {});
    flow.open(group);
    flow.setKeepExisting(true);
    let done = flow.confirm();
    f.finish({ ...applied, status: "stale", entries: 0, notice: "changed" });
    await done;
    expect(flow.canRerun).toBe(true);
    done = flow.rerun();
    expect(f.requests[1]).toEqual({ group: "g00", keep_existing: true });
    f.finish(applied);
    await done;
    expect(flow.outcome?.status).toBe("applied");
    expect(flow.canRerun).toBe(false);
  });

  it("a subtree that grew over siblings offers to arrange the parent, or the whole Project at top level", async () => {
    const f = fakeApi();
    const flow = new ArrangeFlow(f.api, () => {});
    flow.open({ id: "g00_s0", label: "Orders" });
    let done = flow.confirm();
    f.finish({ ...applied, overlaps: ["g00_s1"], parent: "g00" });
    await done;
    expect(flow.followUp()).toEqual({ group: "g00", text: "Arrange the parent Group instead" });
    flow.open(group);
    done = flow.confirm();
    f.finish({ ...applied, overlaps: ["g01"], parent: null });
    await done;
    expect(flow.followUp()).toEqual({ group: null, text: "Arrange the whole Project instead" });
    flow.open(group);
    done = flow.confirm();
    f.finish(applied);
    await done;
    expect(flow.followUp()).toBeNull();
  });

  it("a refused run (another arrangement is active) ends with the message", async () => {
    const f = fakeApi();
    const api: ArrangeApi = {
      ...f.api,
      arrange: () => Promise.reject({ diagnostics: [{ code: "KP1690", message: "an arrangement is already running" }] }),
    };
    const flow = new ArrangeFlow(api, () => {});
    flow.open(null);
    await flow.confirm();
    expect(flow.phase).toBe("done");
    expect(flow.error).toContain("KP1690");
  });
});
