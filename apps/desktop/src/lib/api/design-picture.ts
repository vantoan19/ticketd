import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { DesignPicture as WireDesignPicture } from "./bindings/DesignPicture";
import type { ValidatedWire } from "./validated-wire";

const pictureSchema = lazySchema(() =>
  z.discriminatedUnion("status", [
    z.object({
      status: z.literal("ready"),
      url: z.string(),
      warning: z.string().optional(),
    }),
    z.object({ status: z.literal("later") }),
    z.object({ status: z.literal("unavailable") }),
    z.object({ status: z.literal("unsupported") }),
    z.object({ status: z.literal("stuck") }),
    z.object({ status: z.literal("leaves") }),
    z.object({ status: z.literal("absent") }),
  ]),
);

export type DesignPictureAnswer = ValidatedWire<
  typeof pictureSchema,
  WireDesignPicture
>;

export type DesignPictureRequest = {
  artifactId: string;
  versionId: string;
  /** A screen's or state's ID; null for the first screen. */
  screen: string | null;
  /** The width of the picture in pixels. */
  width: number;
  dark: boolean;
  /** Answer with what is already drawn, and draw nothing. */
  stored?: boolean;
};

/** A screen of work that is not saved, drawn from what was handed over so far. */
export type DesignDraftPictureRequest = {
  attemptId: string;
  /** Names the screen's own Files: while they stay, the picture does. */
  contents: string;
  screen: string;
  width: number;
  dark: boolean;
};

/**
 * The picture of one screen of a version, or of unfinished work. The answer comes when the picture has
 * been drawn, or says that there is none yet.
 */
export const designPictures = {
  async take(request: DesignPictureRequest | DesignDraftPictureRequest) {
    const command =
      "attemptId" in request ? "design_draft_picture" : "design_picture";
    return pictureSchema.parse(
      await invoke(command, { ...request }),
    ) as DesignPictureAnswer;
  },
  /** Writes that picture to a file the person chose. False when there is none. */
  async save(request: DesignPictureRequest, destination: string) {
    return z
      .boolean()
      .parse(await invoke("save_design_picture", { ...request, destination }));
  },
};
