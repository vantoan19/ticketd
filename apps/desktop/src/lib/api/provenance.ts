import { g } from "@/lib/wire-guard";
import type { RecordOrigin as WireRecordOrigin } from "./bindings/RecordOrigin";
import type { ValidatedWire } from "./validated-wire";

export const recordOriginSchema = g.object({
  id: g.string(),
  created_at: g.string(),
  actor: g.string().nullable(),
  device_label: g.string().nullable(),
  checkout_label: g.string().nullable(),
  channel: g.enum(["command_line", "desktop", "automation"]).nullable(),
  source_label: g.string().nullable(),
});

export type RecordOrigin = ValidatedWire<
  typeof recordOriginSchema,
  WireRecordOrigin
>;
