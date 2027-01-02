import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import { attachments } from "./attachments";
import { htmlPreviewSessionSchema } from "./attachments-schemas";
import type { ArtifactDesignStatus as WireDesignStatus } from "./bindings/ArtifactDesignStatus";
import type { DesignVersionChanges as WireChanges } from "./bindings/DesignVersionChanges";
import type { ValidatedWire } from "./validated-wire";

export const designSchema = lazySchema(() => {
  const destination = z.object({
    file: z.string(),
    query: z.string(),
    hash: z.string(),
  });
  const position = z
    .object({ x: z.number().int(), y: z.number().int() })
    .nullable()
    .default(null);
  const page = z.string().default("");
  const screen = z.object({
    id: z.string(),
    title: z.string(),
    width: z.number().int().positive(),
    height: z.number().int().positive(),
    destination,
    page,
    position,
  });
  const state = z.object({
    id: z.string(),
    title: z.string(),
    screen: z.string(),
    destination,
    page,
    position,
  });
  const flow = z.object({
    id: z.string(),
    title: z.string(),
    steps: z.array(z.string()),
  });
  const named = z.object({ id: z.string(), title: z.string() });
  const section = z.object({
    id: z.string(),
    title: z.string(),
    screens: z.array(z.string()),
    page,
    position,
  });
  const note = z.object({
    id: z.string(),
    text: z.string(),
    width: z.number().int().positive().nullable().default(null),
    page,
    section: z.string().nullable().default(null),
    position,
  });
  const limit = z.number().nullable().default(null);
  const control = z.object({
    id: z.string(),
    title: z.string(),
    screen: z.string(),
    part: z.string(),
    variable: z.string(),
    kind: z.enum(["length", "number", "color", "choice"]),
    min: limit,
    max: limit,
    step: limit,
    choices: z
      .array(z.object({ value: z.string(), title: z.string() }))
      .default([]),
  });
  const omission = z.object({
    list: z.enum([
      "screens",
      "states",
      "flows",
      "pages",
      "sections",
      "notes",
      "controls",
    ]),
    entry: z.string(),
    place: z.number().int().nonnegative(),
    name: z.string(),
    line: z.number().int().nonnegative(),
    problem: z.string(),
    fix: z.string(),
    left_out: z.boolean(),
  });
  const missing = z.object({
    screen: z.string(),
    files: z.array(z.string()),
    components: z.array(z.string()),
  });
  return z.object({
    screens: z.array(screen),
    states: z.array(state),
    flows: z.array(flow),
    pages: z.array(named).default([]),
    sections: z.array(section).default([]),
    notes: z.array(note).default([]),
    controls: z.array(control).default([]),
    omitted: z.array(omission).default([]),
    missing: z.array(missing).default([]),
  });
});
const statusSchema = lazySchema(() =>
  z.discriminatedUnion("status", [
    z.object({ status: z.literal("none") }),
    z.object({ status: z.literal("invalid"), problem: z.string() }),
    z.object({ status: z.literal("ready"), design: designSchema }),
  ]),
);

export type ArtifactDesignStatus = ValidatedWire<
  typeof statusSchema,
  WireDesignStatus
>;

const changesSchema = lazySchema(() => {
  const ids = z.array(z.string());
  return z
    .object({
      base_version_id: z.string(),
      base_number: z.number().int(),
      note: z.string().nullable(),
      by: z.string().nullable(),
      comparable: z.boolean(),
      added: ids,
      removed: z.array(z.object({ id: z.string(), title: z.string() })),
      changed: ids,
      resized: ids,
      maybe: ids,
    })
    .nullable();
});

export type DesignChanges = NonNullable<
  ValidatedWire<typeof changesSchema, WireChanges | null>
>;

/** One version's list of screens and its isolated preview. */
export const artifactDesign = {
  async status(artifactId: string, versionId: string) {
    return statusSchema.parse(
      await invoke("artifact_design", { artifactId, versionId }),
    ) as ArtifactDesignStatus;
  },
  async openPreview(artifactId: string, versionId: string) {
    return htmlPreviewSessionSchema.parse(
      await invoke("open_artifact_preview", { artifactId, versionId }),
    );
  },
  /** What a version changed from the one before it; none for a first version. */
  async changes(artifactId: string, versionId: string) {
    return changesSchema.parse(
      await invoke("design_changes", { artifactId, versionId }),
    ) as DesignChanges | null;
  },
  closePreview(token: string) {
    return attachments.closeHtmlPreview(token);
  },
};
