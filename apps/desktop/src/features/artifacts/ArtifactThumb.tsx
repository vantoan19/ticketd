import { DesktopIcon } from "@/components/ui/desktop-icon";
import { AttachmentThumbnail } from "@/features/attachments/AttachmentThumbnail";
import type { ArtifactType, ArtifactLibraryEntry } from "@/lib/api/artifacts";
import type { Attachment } from "@/lib/api/attachments";
import { fileIcon, typeIcons } from "./artifact-words";

export type ThumbSource = ArtifactLibraryEntry["thumbnail"];

const PICTURE = /\.(png|jpe?g|gif|webp|bmp|svg|pdf)$/i;

export function thumbnailName(thumbnail: ThumbSource) {
  return thumbnail?.locator.split("/").pop();
}

/** The picture of an Artifact: its own picture or first page, else its kind's mark. */
export function ArtifactThumb({
  type,
  thumbnail,
}: {
  type: ArtifactType;
  thumbnail: ThumbSource;
}) {
  const filename = thumbnailName(thumbnail);
  const file: Attachment | null =
    thumbnail && filename && PICTURE.test(filename)
      ? {
          id: thumbnail.attachment_id,
          display_name: filename,
          original_filename: filename,
          size_bytes: 0,
          kind: "local_snapshot",
          locator: thumbnail.locator,
        }
      : null;
  return (
    <span className="artifact-thumb" aria-hidden="true">
      {file ? (
        <AttachmentThumbnail file={file} size="navigator" />
      ) : (
        <DesktopIcon
          name={
            type === "file" && filename ? fileIcon(filename) : typeIcons[type]
          }
          size={20}
        />
      )}
    </span>
  );
}
