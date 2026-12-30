import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import { attachments } from "./attachments";
import { htmlPreviewSessionSchema } from "./attachments-schemas";
import type { ArtifactDesignStatus as WireDesignStatus } from "./bindings/ArtifactDesignStatus";
import type { ValidatedWire } from "./validated-wire";

export const designSchema = lazySchema(() => {
  const destination = z.object({
    file: z.string(),
    query: z.string(),
    hash: z.string(),
  });
  const screen = z.object({
    id: z.string(),
    title: z.string(),
    width: z.number().int().positive(),
    height: z.number().int().positive(),
    destination,
  });
  const state = z.object({
    id: z.string(),
    title: z.string(),
    screen: z.string(),
    destination,
  });
  const flow = z.object({
    id: z.string(),
    title: z.string(),
    steps: z.array(z.string()),
  });
  return z.object({
    screens: z.array(screen),
    states: z.array(state),
    flows: z.array(flow),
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
  closePreview(token: string) {
    return attachments.closeHtmlPreview(token);
  },
};
