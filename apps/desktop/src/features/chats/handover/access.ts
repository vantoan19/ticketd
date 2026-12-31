import { z } from "zod";
import type { HandoverAccessView } from "@/lib/api/bindings/HandoverAccessView";
import type { ValidatedWire } from "@/lib/api/validated-wire";

const kindChoice = z.enum(["allow", "ask", "block", "mixed"]).nullable();

/** A part that is null could not be checked. It never means there is nothing. */
export const handoverAccessSchema = z.object({
  folder: z
    .object({
      path: z.string(),
      worktree: z.object({ path: z.string(), branch: z.string() }).nullable(),
      available: z.boolean(),
    })
    .nullable(),
  records: z
    .array(
      z.object({
        kind: z.enum(["project", "ticket", "document", "plan"]),
        id: z.string(),
        reference: z.string().nullable(),
        title: z.string(),
      }),
    )
    .nullable(),
  terminals: z
    .array(
      z.object({
        id: z.string(),
        title: z.string(),
        shell_name: z.string(),
        running: z.boolean(),
      }),
    )
    .nullable(),
  services: z
    .array(
      z.object({
        connector: z.string(),
        name: z.string(),
        state: z.enum(["ready", "signed_out", "unavailable"]),
        choices: z.object({
          read: kindChoice,
          send: kindChoice,
          change: kindChoice,
          delete: kindChoice,
        }),
      }),
    )
    .nullable(),
  unknown: z.array(
    z.object({
      kind: z.enum(["harness_tools", "computer"]),
      sentence: z.string(),
    }),
  ),
  version: z.string(),
});

/** What the destination of a handoff can still open, whether or not it is sent. */
export type HandoverAccess = ValidatedWire<
  typeof handoverAccessSchema,
  HandoverAccessView
>;
