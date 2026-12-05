import { z } from "zod";
import { lazySchema } from "./lazy-schema";

export const recordOriginSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    created_at: z.string(),
    actor: z.string().nullable(),
    device_label: z.string().nullable(),
    checkout_label: z.string().nullable(),
    channel: z.enum(["command_line", "desktop", "automation"]).nullable(),
    source_label: z.string().nullable(),
  }),
);

export type RecordOrigin = z.infer<typeof recordOriginSchema>;
