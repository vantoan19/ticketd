import { beforeEach, describe, expect, it, vi } from "vitest";
import { plansClient } from "./plans";
import {
  planFeedFixture,
  planRecordBridge,
  planRecordFixture,
  planUpdateFixture,
} from "@/test/plan-record-fixture";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

describe("plansClient Plan record methods", () => {
  beforeEach(() => invoke.mockReset());

  it("reads the record and the feed through the bridge commands", async () => {
    const update = planUpdateFixture();
    invoke.mockImplementation(
      async (cmd: string, args?: unknown) =>
        planRecordBridge({
          record: planRecordFixture({ update_count: 1 }),
          feed: planFeedFixture([update]),
        })(cmd, args) ?? null,
    );
    expect((await plansClient.record("p")).update_count).toBe(1);
    expect(await plansClient.recordFeed("p", 5, 0, true)).toHaveLength(1);
    expect(invoke).toHaveBeenLastCalledWith("plan_record_feed", {
      planId: "p",
      limit: 5,
      offset: 0,
      updatesOnly: true,
    });
    expect((await plansClient.update("p", update.id))?.id).toBe(update.id);
  });

  it("sends writes with a request id and the contract's argument names", async () => {
    invoke.mockResolvedValue(planUpdateFixture());
    await plansClient.addUpdate("p", "Hi", "More", null);
    expect(invoke).toHaveBeenLastCalledWith(
      "add_plan_update",
      expect.objectContaining({
        planId: "p",
        brief: "Hi",
        details: "More",
        existingDocumentId: null,
        requestId: expect.any(String),
      }),
    );
    await plansClient.editUpdate("p", "u", "Edited");
    expect(invoke).toHaveBeenLastCalledWith(
      "edit_plan_update",
      expect.objectContaining({ patch: { brief: "Edited" } }),
    );
    invoke.mockResolvedValue(undefined);
    await plansClient.setFile("p", "a", true);
    expect(invoke).toHaveBeenLastCalledWith(
      "set_plan_attachment",
      expect.objectContaining({ attachmentId: "a", present: true }),
    );
    await plansClient.markUpdatesRead("p", "t");
    expect(invoke).toHaveBeenLastCalledWith("mark_plan_updates_read", {
      planId: "p",
      through: "t",
    });
  });
});
