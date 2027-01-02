/** A Design's edits by hand: the draft on this computer, and saving it. */
import { listen } from "@tauri-apps/api/event";
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { DesignControlValue as WireControlValue } from "./bindings/DesignControlValue";
import type { DesignEdit } from "./bindings/DesignEdit";
import type { DesignHand as WireHand } from "./bindings/DesignHand";
import type { DesignHandSave as WireSave } from "./bindings/DesignHandSave";
import type { DesignWords as WireWords } from "./bindings/DesignWords";
import type { CombineSide } from "./bindings/CombineSide";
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
    z.object({
      kind: z.literal("text"),
      screen: z.string(),
      file: z.string(),
      from: z.string(),
      to: z.string(),
      address: z.string(),
      digest: z.string(),
    }),
    z.object({
      kind: z.literal("value"),
      screen: z.string(),
      file: z.string(),
      variable: z.string(),
      from: z.string(),
      to: z.string(),
      digest: z.string(),
    }),
  ]);
});

const choiceSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    screens: z.array(z.string()),
    title: z.string(),
    subject: z.string(),
    yours: z.string(),
    theirs: z.string(),
    can_yours: z.boolean(),
    can_theirs: z.boolean(),
    chosen: z.enum(["yours", "theirs"]).nullable(),
  }),
);

const handSchema = lazySchema(() =>
  z.object({
    artifact_id: z.string(),
    version_id: z.string(),
    version_number: z.number(),
    carried_from: z.number().nullable(),
    choices: z.array(choiceSchema),
    by: z.string().nullable(),
    was: z.record(z.string(), z.string()),
    buttons: z.array(z.string()),
    steps: z.array(z.array(editSchema)),
    redo: z.boolean(),
  }),
);

const wordsSchema = lazySchema(() =>
  z.discriminatedUnion("status", [
    z.object({
      status: z.literal("editable"),
      file: z.string(),
      digest: z.string(),
      also: z.array(z.string()),
    }),
    z.object({
      status: z.literal("refused"),
      why: z.enum(["not_text", "not_found", "repeated", "elsewhere"]),
    }),
  ]),
);

const controlsSchema = lazySchema(() =>
  z.array(
    z.object({
      id: z.string(),
      file: z.string(),
      digest: z.string(),
      value: z.string().nullable(),
    }),
  ),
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
export type DesignWords = ValidatedWire<typeof wordsSchema, WireWords>;
export type DesignChoice = DesignHand["choices"][number];
export type DesignTextEdit = Extract<DesignEdit, { kind: "text" }>;
export type DesignValueEdit = Extract<DesignEdit, { kind: "value" }>;
export type DesignControlValue = ValidatedWire<
  typeof controlsSchema,
  WireControlValue[]
>[number];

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
  /** Whether the words shown at `address` can be changed in place. */
  words: async (
    artifactId: string,
    versionId: string,
    screen: string,
    words: string,
    address: string,
  ) =>
    wordsSchema.parse(
      await invoke("design_words", {
        artifactId,
        versionId,
        screen,
        words,
        address,
      }),
    ),
  decide: async (artifactId: string, choice: string, side: CombineSide) =>
    handSchema
      .nullable()
      .parse(await invoke("design_hand_decide", { artifactId, choice, side })),
  /** What the controls of a screen find in its page, without the draft. */
  controls: async (artifactId: string, versionId: string, screen: string) =>
    controlsSchema.parse(
      await invoke("design_controls", { artifactId, versionId, screen }),
    ),
  /** Takes these steps out of the draft, as Cancel does. */
  drop: async (artifactId: string, edits: DesignEdit[]) =>
    handSchema
      .nullable()
      .parse(await invoke("design_hand_drop", { artifactId, edits })),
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
