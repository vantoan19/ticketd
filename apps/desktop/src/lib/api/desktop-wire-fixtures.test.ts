import { describe, expect, it } from "vitest";
import { runAgainSchema } from "@/features/automations/client";
import { harnessSnapshotSchema } from "@/features/chats/client";
import type { PluginSignInChoice } from "./bindings/PluginSignInChoice";
import type { NewChatInput } from "./bindings/NewChatInput";
import { pluginConnectorIds } from "./bindings/PluginConnectorId";
import type { TicketPatch } from "./bindings/TicketPatch";
import fixtures from "./bindings/wire-fixtures.json";
import { planFeedEntrySchema } from "./plan-records";
import { connectorSchema, folderConnectSchema } from "./plugins";
import { pluginSignInChoiceSchema } from "./sources";

describe("Rust desktop wire examples", () => {
  it("parses built-in and folder connector directory entries", () => {
    const [builtIn, folder] = fixtures.plugins.directory;
    expect(connectorSchema.parse(builtIn)).toMatchObject({
      id: "linear",
      linear_sources: [{ id: "linear-source" }],
    });
    expect(folder).not.toHaveProperty("linear_sources");
    expect(folderConnectSchema.parse(folder)).toMatchObject({
      id: "plugin:example:notes",
      plugin_name: "example",
      program: { command: "./notes" },
      refresh_failure: null,
    });
  });

  it.each(Object.values(pluginConnectorIds))(
    "accepts the built-in connector ID %s",
    (id) => {
      const [builtIn] = fixtures.plugins.directory;
      expect(connectorSchema.parse({ ...builtIn, id }).id).toBe(id);
    },
  );

  it.each([
    "unknown-connector",
    "plugin:example",
    "plugin::notes",
    "plugin:example:",
  ])("rejects the invalid connector ID %s", (id) => {
    const [builtIn] = fixtures.plugins.directory;
    expect(connectorSchema.safeParse({ ...builtIn, id }).success).toBe(false);
  });

  it("parses a present and absent source sign-in choice", () => {
    const [choice, absent] = fixtures.plugins
      .signIns satisfies (PluginSignInChoice | null)[];
    const schema = pluginSignInChoiceSchema.nullable();
    expect(schema.parse(choice)).toMatchObject({
      approval: "folder-approval",
      secret_fields: ["token"],
    });
    expect(schema.parse(absent)).toBeNull();
  });

  it("parses a queued rerun and a rerun that needs connector review", () => {
    const { queued, review } = fixtures.plugins.runAgain;
    expect(runAgainSchema.parse(queued)).toMatchObject({
      id: "automation-run",
      status: "queued",
    });
    expect(runAgainSchema.parse(review)).toEqual({
      connector_effects: [
        {
          id: "call",
          connector: "plugin:example:notes",
          tool: "update_note",
          target: "Example note",
          link: null,
          confirmed: false,
        },
      ],
    });
  });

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
