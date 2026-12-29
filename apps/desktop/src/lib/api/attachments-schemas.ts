import { z } from "zod";
import { lazySchema } from "@/lib/api/lazy-schema";
import { recordOriginZodSchema } from "@/lib/api/zod-shared";

export const htmlPreviewSessionSchema = lazySchema(() =>
  z
    .object({
      url: z.url(),
      origin: z.string().regex(/^http:\/\/127\.0\.0\.1:\d+$/),
      token: z.string().regex(/^[0-9a-f]{64}$/),
      nonce: z.string().regex(/^[0-9a-f]{64}$/),
      linkNonce: z.string().regex(/^[0-9a-f]{64}$/),
      pages: z.array(z.string()),
    })
    .refine(({ url, origin, token }) => {
      const prefix = `/p/${token}/`;
      if (!url.startsWith(origin + prefix)) return false;
      try {
        const { pathname } = new URL(url);
        return (
          pathname.startsWith(prefix) &&
          decodeURIComponent(pathname.slice(prefix.length)).length > 0
        );
      } catch {
        return false;
      }
    }, "Invalid HTML preview session URL"),
);
export type HtmlPreviewSession = z.infer<typeof htmlPreviewSessionSchema>;

export const attachmentZodSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    display_name: z.string(),
    original_filename: z.string(),
    size_bytes: z.number().nonnegative().nullable(),
    kind: z.enum(["local_snapshot", "external_reference"]),
    uploaded_copy: z.boolean().optional(),
    locator: z.string(),
    quarantined: z.boolean().optional(),
    purge_state: z.enum(["retained", "pending", "purged"]).optional(),
    added_at: z.string().nullable().optional(),
    origin: recordOriginZodSchema.nullish(),
    link_origin: recordOriginZodSchema.nullish(),
  }),
);
export type Attachment = z.infer<typeof attachmentZodSchema>;

export const driveCopyStatusSchema = lazySchema(() =>
  z.enum(["unchanged", "changed", "unknown", "unsupported", "unavailable"]),
);

export const driveDestinationSchema = lazySchema(() =>
  z.object({
    connection_id: z.string(),
    folder_id: z.string(),
    resource_key: z.string().nullable(),
  }),
);
export type DriveUploadDestination = z.infer<typeof driveDestinationSchema>;

export const attachmentUploadDestinationSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("local") }),
    z.object({
      kind: z.literal("google_drive"),
      destination: driveDestinationSchema,
      folder_name: z.string(),
      /** The Google account the folder was chosen with, when it is known. */
      account: z.string().nullish(),
      /** The Workspace folder whose Uploads folder this is, while it is one. */
      sync_folder: z.string().nullish(),
    }),
  ]),
);
export type AttachmentUploadDestination = z.infer<
  typeof attachmentUploadDestinationSchema
>;

/**
 * A raw IPC response arrives as bytes or an ArrayBuffer (compared by tag, not by realm). When
 * Tauri's custom protocol fails it retries through postMessage, which delivers the same bytes
 * as a plain array of integers from 0 to 255; anything else in an array is not bytes.
 */
export function rawBytes(value: unknown, what: string): Uint8Array {
  if (
    value instanceof Uint8Array ||
    Object.prototype.toString.call(value) === "[object Uint8Array]"
  )
    return value as Uint8Array;
  if (Object.prototype.toString.call(value) === "[object ArrayBuffer]")
    return new Uint8Array(value as ArrayBuffer);
  if (
    Array.isArray(value) &&
    value.every((byte) => Number.isInteger(byte) && byte >= 0 && byte <= 255)
  )
    return Uint8Array.from(value as number[]);
  throw new Error(`The ${what} did not arrive as bytes.`);
}
