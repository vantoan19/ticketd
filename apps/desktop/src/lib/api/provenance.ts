import { g } from "@/lib/wire-guard";
import type { RecordOrigin as WireRecordOrigin } from "./bindings/RecordOrigin";
import type { ValidatedWire } from "./validated-wire";

export const recordOriginSchema = g.object({
  id: g.string(),
  created_at: g.string(),
  actor: g.string().nullable(),
  agent_id: g.string().optional(),
  device_label: g.string().nullable(),
  checkout_label: g.string().nullable(),
  channel: g.enum(["command_line", "desktop", "automation"]).nullable(),
  source_label: g.string().nullable(),
  outcome: g
    .object({
      id: g.string(),
      name: g.string(),
      kind: g
        .enum(["change_requested", "answered", "paused", "accepted", "outcome"])
        .nullable()
        .optional(),
      visit: g.string().nullable().optional(),
      source_visit: g.string().nullable().optional(),
      activity_id: g.string().nullable().optional(),
    })
    .nullable()
    .optional(),
});

export type RecordOrigin = ValidatedWire<
  typeof recordOriginSchema,
  WireRecordOrigin
>;
