import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { useState, type Ref } from "react";
import type { ThumbnailAvailability } from "@/features/sync-review/availability";
import type { Attachment } from "@/lib/api/attachments";
import { useNearStill, type Still } from "./attachment-still";
import { fileType, type FileFamily } from "./file-words";
import "./attachment-thumbnail.css";

const ICONS: Record<FileFamily, DesktopIconName> = {
  image: "FileImage",
  audio: "FileHeadphone",
  video: "FilePlay",
  text: "FileText",
  code: "FileCode",
  table: "FileSpreadsheet",
  pdf: "FileText",
  archive: "Archive",
  file: "File",
};

/** The glyph of a file's family: image, audio, video, text, code, table, archive (AT-24). */
export function FileIcon({
  family,
  className,
}: {
  family: FileFamily;
  className?: string;
}) {
  const icon = <DesktopIcon name={ICONS[family]} size="inherit" />;
  // The class goes on a wrapper: the icon's own look is not restyled.
  return className ? <span className={className}>{icon}</span> : icon;
}

type ThumbnailSize =
  "icon" | "row" | "tile" | "navigator" | "stack" | "strip" | "contact";

/**
 * Decorative only: the file's authored name and actions remain outside the thumbnail.
 * Images sit on a checkerboard so a white or transparent one stays visible.
 */
export function AttachmentThumbnail({
  file,
  size = "icon",
  storage,
}: {
  file: Attachment;
  size?: ThumbnailSize;
  storage?: ThumbnailAvailability | undefined;
}) {
  const thumbnail = useNearStill(
    file,
    size === "navigator" ||
      size === "stack" ||
      size === "strip" ||
      size === "contact"
      ? "picture-or-pdf"
      : "picture",
    storage,
  );
  return (
    <AttachmentThumbnailFrame
      family={fileType(file.original_filename).family}
      size={size}
      {...thumbnail}
    />
  );
}

export function AttachmentThumbnailFrame({
  ref,
  family,
  size,
  still,
  fallbackLabel,
}: {
  ref: Ref<HTMLSpanElement>;
  family: FileFamily;
  size: ThumbnailSize;
  still: Still | null;
  fallbackLabel?: string;
}) {
  const [failedPdf, setFailedPdf] = useState<string | null>(null);
  const picture = still?.kind === "image" ? still : null;
  const pdf = still?.kind === "pdf" && failedPdf !== still.url ? still : null;
  const shown = picture?.loaded || pdf;
  return (
    <span
      ref={ref}
      className="file-thumb"
      data-size={size === "icon" ? undefined : size}
      data-image={shown ? "" : undefined}
      aria-hidden="true"
    >
      {!shown &&
        (fallbackLabel ? (
          <span className="file-thumb-fallback">
            <FileIcon family={family} />
            <span>{fallbackLabel}</span>
          </span>
        ) : (
          <FileIcon family={family} />
        ))}
      {picture && (
        <img
          key={picture.url}
          src={picture.url}
          hidden={!picture.loaded}
          alt=""
          onLoad={picture.onLoad}
          onError={picture.onError}
        />
      )}
      {pdf && (
        <img
          data-paper=""
          src={pdf.url}
          alt=""
          onError={() => setFailedPdf(pdf.url)}
        />
      )}
    </span>
  );
}
