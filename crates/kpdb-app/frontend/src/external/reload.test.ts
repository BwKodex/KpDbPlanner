import { describe, expect, it } from "vitest";
import { Controller, type Api } from "../controller";
import type { ChangeEvent } from "../generated/ChangeEvent";
import type { ObjectDetails } from "../generated/ObjectDetails";
import type { ProjectSummary } from "../generated/ProjectSummary";
import type { Scene } from "../generated/Scene";
import type { Status } from "../generated/Status";

const status: Status = { dirty: false, can_undo: false, can_redo: false, errors: 0, warnings: 0 };

// An external reload reaches the frontend as a `reset` change event. The
// selection must survive it and show the new content; the viewport is not
// the controller's business, so it cannot be disturbed by one.
describe("an automatic reload after an external change", () => {
  it("keeps the selected Object and refetches its details", async () => {
    let name = "Customer";
    const api: Api = {
      openProject: async (path) => ({ path, name: "p", groups: [], objects: [], layout: null, layouts: [], status }) as ProjectSummary,
      summary: async () => ({ path: "/p", name: "p", groups: [], objects: [], layout: null, layouts: [], status }),
      sceneUpdate: async () => ({
        kind: "full",
        serial: 1,
        scene: { layout: null, nodes: [], label_color: "#000000", hidden: [], links: [] } as Scene,
      }),
      objectDetails: async (id) => ({ header: { id, display_name: name } }) as unknown as ObjectDetails,
    };
    const c = new Controller(api, "light");
    await c.open("/p");
    await c.select("customer");
    expect(c.state.details?.header.display_name).toBe("Customer");

    name = "Client"; // another program edited the file
    const reload: ChangeEvent = { revision: 1, changed_ids: [], reset: true, status };
    await c.handleChange(reload);

    expect(c.state.details?.header.id).toBe("customer");
    expect(c.state.details?.header.display_name).toBe("Client");
  });
});
