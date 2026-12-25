import { DesktopIcon } from "@/components/ui/desktop-icon";
import { AttachmentThumbnail } from "@/features/attachments/AttachmentThumbnail";
import type { ArtifactType, ArtifactLibraryEntry } from "@/lib/api/artifacts";
import type { Attachment } from "@/lib/api/attachments";
import { fileIcon, typeIcons } from "./artifact-words";

export type ThumbSource = ArtifactLibraryEntry["thumbnail"];

const PICTURE = /\.(png|jpe?g|gif|webp|bmp|svg|pdf)$/i;

/** A drawn waveform: the same for every audio Artifact, not a reading of its sound. */
const WAVE = Array.from(
  { length: 44 },
  (_, bar) =>
    `${12 + Math.abs(70 * Math.sin(bar * 0.32) * Math.cos(bar * 0.97))}%`,
);

/**
 * The picture of an Artifact: its own picture or first page. A kind without one
 * gets a drawn cover that shows no content, or its kind's mark.
 */
export function ArtifactThumb({
  type,
  thumbnail,
  primary,
}: {
  type: ArtifactType;
  thumbnail: ThumbSource;
  /** The name of the primary File, for the mark of a plain file without a picture. */
  primary: string | undefined;
}) {
  const filename = thumbnail?.locator.split("/").pop();
  const file: Attachment | null =
    thumbnail && filename && PICTURE.test(filename)
      ? {
          id: thumbnail.target ?? thumbnail.attachment_id,
          display_name: filename,
          original_filename: filename,
          size_bytes: 0,
          kind: "local_snapshot",
          locator: thumbnail.locator,
        }
      : null;
  return (
    <span
      className="artifact-thumb"
      data-page={/\.pdf$/i.test(primary ?? filename ?? "") || undefined}
      aria-hidden="true"
    >
      {file ? (
        <AttachmentThumbnail file={file} size="navigator" />
      ) : type === "video" ? (
        <span className="artifact-cover is-video">
          <DesktopIcon name="CirclePlay" size={18} />
        </span>
      ) : type === "audio" ? (
        <span className="artifact-cover is-wave">
          {WAVE.map((height, bar) => (
            <i key={bar} style={{ height }} />
          ))}
        </span>
      ) : type === "spreadsheet" ? (
        <span className="artifact-cover is-sheet" />
      ) : type === "presentation" ? (
        <span className="artifact-cover is-slide">
          <i />
          <i />
        </span>
      ) : (
        <DesktopIcon
          name={
            type === "file" && primary ? fileIcon(primary) : typeIcons[type]
          }
          size={20}
        />
      )}
    </span>
  );
}
