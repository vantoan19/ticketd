import { z } from "zod";
import { artifactTypeSchema } from "@/lib/api/artifacts";
import { invoke } from "@/lib/api/bridge-failure";
import { fileLocatorSchema } from "@/lib/api/discussions";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ArtifactFeedback as WireFeedback } from "./bindings/ArtifactFeedback";
import type { ValidatedWire } from "./validated-wire";

const feedbackSchema = lazySchema(() =>
  z.object({
    discussion_id: z.string().nullable(),
    artifact_id: z.string(),
    version_id: z.string(),
    title: z.string(),
    artifact_type: artifactTypeSchema,
    number: z.number().int(),
    saved_by: z.string().nullable(),
    member: z.string(),
    primary: z.boolean(),
    locator: fileLocatorSchema.nullable(),
    available: z.boolean(),
    comments: z.array(
      z.object({ agent: z.string().nullable(), body: z.string() }),
    ),
    link: z.string(),
  }),
);
const listSchema = lazySchema(() => z.array(feedbackSchema));

export type ArtifactFeedback = ValidatedWire<
  typeof feedbackSchema,
  WireFeedback
>;

/** What is sent: one discussion, or a whole version with nothing said about it. */
export type FeedbackSubject =
  { discussionId: string } | { artifactId: string; versionId: string };

/** What a draft can refer to: the subject first, then the other open discussions. */
export const artifactFeedback = async (subject: FeedbackSubject) =>
  listSchema.parse(
    await ("discussionId" in subject
      ? invoke("artifact_feedback", { discussionId: subject.discussionId })
      : invoke("artifact_version_feedback", {
          id: subject.artifactId,
          versionId: subject.versionId,
        })),
  );
