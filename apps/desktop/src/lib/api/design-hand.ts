/** A Design's edits by hand: the draft on this computer, and saving it. */
import { listen } from "@tauri-apps/api/event";
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { DesignEdit } from "./bindings/DesignEdit";
import type { DesignHand as WireHand } from "./bindings/DesignHand";
import type { DesignHandSave as WireSave } from "./bindings/DesignHandSave";
import type { ValidatedWire } from "./validated-wire";

export type { DesignEdit };

const editSchema = lazySchema(() => {
  const position = z.object({ x: z.number().int(), y: z.number().int() });
  const change = { id: z.string(), from: z.string(), to: z.string() };
  const added = { id: z.string(), page: z.string(), position };
  const removed = { id: z.string(), from: z.string() };
  return z.discriminatedUnion("kind", [
    z.object({
      kind: z.literal("move"),
      thing: z.enum(["screen", "section", "note"]),
      id: z.string(),
      from: position.nullable(),
      to: position,
    }),
    z.object({ kind: z.literal("section_title"), ...change }),
    z.object({ kind: z.literal("note_text"), ...change }),
    z.object({
      kind: z.literal("add_section"),
      title: z.string(),
      ...added,
    }),
    z.object({ kind: z.literal("add_note"), text: z.string(), ...added }),
    z.object({ kind: z.literal("remove_section"), ...removed }),
    z.object({ kind: z.literal("remove_note"), ...removed }),
  ]);
});

const handSchema = lazySchema(() =>
  z.object({
    artifact_id: z.string(),
    version_id: z.string(),
    version_number: z.number().nullable(),
    current: z.boolean(),
    steps: z.array(z.array(editSchema)),
    redo: z.boolean(),
  }),
);

const saveSchema = lazySchema(() =>
  z.discriminatedUnion("status", [
    z.object({
      status: z.literal("saved"),
      version_id: z.string(),
      number: z.number(),
    }),
    z.object({ status: z.literal("newer") }),
  ]),
);

export type DesignHand = ValidatedWire<typeof handSchema, WireHand>;
export type DesignHandSave = ValidatedWire<typeof saveSchema, WireSave>;

export const designHand = {
  get: async (artifactId: string) =>
    handSchema.nullable().parse(await invoke("design_hand", { artifactId })),
  keep: async (artifactId: string, versionId: string, edits: DesignEdit[]) =>
    handSchema.parse(
      await invoke("design_hand_keep", { artifactId, versionId, edits }),
    ),
  /** Undo with `back`, or redo. */
  step: async (artifactId: string, back: boolean) =>
    handSchema
      .nullable()
      .parse(await invoke("design_hand_step", { artifactId, back })),
  discard: async (artifactId: string) => {
    await invoke("design_hand_discard", { artifactId });
  },
  save: async (requestId: string, artifactId: string, note: string) =>
    saveSchema.parse(
      await invoke("design_hand_save", { requestId, artifactId, note }),
    ),
  /** A window changed the edits of the Design it names. */
  changed: (onChanged: (artifactId: string) => void) =>
    listen<string>("design-hand-changed", (event) => onChanged(event.payload)),
};
