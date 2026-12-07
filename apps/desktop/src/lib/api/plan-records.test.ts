import { describe, expect, it } from "vitest";
import {
  planEventSchema,
  planFeedEntrySchema,
  planRecordSchema,
  planUpdateSchema,
  updateDetailsSchema,
} from "./plan-records";
import {
  planEventFixture,
  planFeedFixture,
  planRecordFixture,
  planUpdateFixture,
} from "@/test/plan-record-fixture";

describe("Plan record schemas", () => {
  it("parses a Plan update and its details", () => {
    const details = { heading: "Notes", trashed: false, attached: true };
    expect(updateDetailsSchema.parse(details)).toEqual(details);
    const update = planUpdateFixture({ details, supporting_document_id: "d" });
    expect(planUpdateSchema.parse(update)).toEqual(update);
  });

  it("parses all five automatic event kinds", () => {
    const events = [
      planEventFixture({ kind: "plan_renamed", from: "a", to: "b" }),
      planEventFixture({ kind: "plan_purpose_changed" }),
      planEventFixture({
        kind: "plan_spec_changed",
        from: null,
        to: "doc",
        to_heading: "Spec",
      }),
      planEventFixture({
        kind: "plan_archived_or_reactivated",
        archived: true,
      }),
      planEventFixture({
        kind: "plan_evidence_changed",
        evidence_kind: "commit",
        name: "commit",
        added: true,
      }),
    ];
    for (const event of events) {
      expect(planEventSchema.parse(event)).toEqual(event);
    }
    expect(() =>
      planEventSchema.parse({ ...events[0], kind: "other" }),
    ).toThrow();
  });

  it("parses authored and automatic feed entries", () => {
    const feed = planFeedFixture([
      planUpdateFixture(),
      planEventFixture({ kind: "plan_purpose_changed" }),
    ]);
    expect(feed.map((entry) => planFeedEntrySchema.parse(entry))).toEqual(feed);
  });

  it("parses a Plan record", () => {
    const record = planRecordFixture({
      update_count: 1,
      unread: true,
      latest_update: {
        activity_id: "update-1",
        brief: { text: "Hi", truncated: false },
        reported_at: "2026-12-01T10:00:00Z",
        updated_at: "2026-12-01T10:00:00Z",
        editing_agent: null,
        supporting_document_id: null,
      },
    });
    expect(planRecordSchema.parse(record)).toEqual(record);
  });
});
