import type { Attachment } from "@/lib/api/attachments";
import type { BrowseTicket } from "@/lib/api/client";

export type CoverImage = NonNullable<
  Extract<BrowseTicket, { cover_image?: unknown }>["cover_image"]
>;

/** The card's cover as the attachment record its still is read from. */
export function coverAttachment(image: CoverImage): Attachment {
  return {
    id: image.id,
    display_name: image.display_name,
    original_filename: image.original_filename,
    size_bytes: 1,
    kind: "local_snapshot",
    uploaded_copy: false,
    locator: image.locator,
    quarantined: false,
    purge_state: "retained",
    added_at: null,
  };
}
