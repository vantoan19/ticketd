import { describe, expect, it } from "vitest";
import { harnessSnapshotSchema } from "@/features/chats/client";
import type { NewChatInput } from "./bindings/NewChatInput";
import type { TicketPatch } from "./bindings/TicketPatch";
import fixtures from "./bindings/wire-fixtures.json";
import { planFeedEntrySchema } from "./plan-records";

describe("Rust desktop wire examples", () => {
  it("accepts a New Chat request with defaulted fields omitted", () => {
    const input = fixtures.newChat satisfies NewChatInput;
    expect(input).toHaveProperty("message", "Start here");
  });

  it("preserves omitted, null, and set Ticket project IDs", () => {
    const { omitted, cleared, set } = fixtures.ticketPatch satisfies Record<
      string,
      TicketPatch
    >;
    expect(omitted).not.toHaveProperty("project_id");
    expect(cleared).toHaveProperty("project_id", null);
    expect(set).toHaveProperty("project_id", "project-id");
    expect(set.expected_status_history_number).toBe(4_294_967_296);
  });

  it("parses the flattened Plan Activity event with nullable fields", () => {
    expect(planFeedEntrySchema.parse(fixtures.planEvent)).toEqual({
      type: "automatic",
      event: {
        kind: "plan_spec_changed",
        id: "event-id",
        plan_id: "plan-id",
        occurred_at: "2026-12-15T12:00:00Z",
        editing_agent: null,
        from: "original-spec-id",
        to: null,
        to_heading: null,
      },
    });
  });

  it("parses the monotonic HarnessSnapshotView fixture with retained usage and stale catalog", () => {
    const parsed = harnessSnapshotSchema.parse(fixtures.harnessSnapshot);
    expect(parsed.seq).toBe(3);
    expect(parsed.target_seq).toBe(2);
    expect(parsed.harness_id).toBe("codex");
    expect(parsed.usage?.previous?.windows[0]?.used_percent).toBe(25);
    expect(parsed.catalog.stale).toBe(true);
    expect(parsed.catalog.options?.models[0]?.id).toBe("model-default");
  });
});
