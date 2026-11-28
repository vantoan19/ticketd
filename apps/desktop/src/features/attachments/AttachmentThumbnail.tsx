import { useState } from "react";
import {
  Archive,
  File,
  FileAudio,
  FileCode,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileVideo,
} from "lucide-react";
import type { Attachment } from "@/lib/api/attachments";
import { useStill } from "./attachment-still";
import { useNearViewport } from "./use-near-viewport";
import { fileType, type FileFamily } from "./file-words";
import "./attachment-thumbnail.css";

const ICONS: Record<FileFamily, typeof File> = {
  image: FileImage,
  audio: FileAudio,
  video: FileVideo,
  text: FileText,
  code: FileCode,
  table: FileSpreadsheet,
  pdf: FileText,
  archive: Archive,
  file: File,
};

/** The glyph of a file's family: image, audio, video, text, code, table, archive (AT-24). */
export function FileIcon({
  family,
  className,
}: {
  family: FileFamily;
  className?: string;
}) {
  const Icon = ICONS[family];
  return <Icon aria-hidden="true" {...(className && { className })} />;
}

/**
 * Decorative only: the file's authored name and actions remain outside the thumbnail.
 * `icon` is the 36px tile of the rail and pickers, `row` the 24px tile of a
 * library row, `tile` the 96×72 image tile a Chat message shows. Images sit
 * on a checkerboard so a white or transparent one stays visible.
 */
export function AttachmentThumbnail({
  file,
  size = "icon",
  available = true,
}: {
  file: Attachment;
  size?: "icon" | "row" | "tile" | "navigator" | "strip";
  available?: boolean;
}) {
  const [ref, near] = useNearViewport<HTMLSpanElement>();
  const still = useStill(
    file,
    near && available,
    size === "navigator" || size === "strip" ? "picture-or-pdf" : "picture",
  );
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
      {!shown && <FileIcon family={fileType(file.original_filename).family} />}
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
        <img src={pdf.url} alt="" onError={() => setFailedPdf(pdf.url)} />
      )}
    </span>
  );
}
