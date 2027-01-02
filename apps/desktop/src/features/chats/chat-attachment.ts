import { z } from "zod";

/** A file kept with a Chat message. */
export const chatAttachmentSchema = z.object({
  id: z.string(),
  name: z.string(),
  media_type: z.string(),
});
export type ChatAttachment = z.infer<typeof chatAttachmentSchema>;
