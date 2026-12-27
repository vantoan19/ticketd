import type {
  Attachment,
  AttachmentBrowseType,
  AttachmentFamily,
  AttachmentHome,
  AttachmentProtectionSummary,
} from "@/lib/api/attachments";
import { formatSize } from "./format-size";

/** What a file is, for its icon: one glyph per family (shell AT-24). */
export type FileFamily = AttachmentFamily;

export const FILE_TYPE_LABELS = {
  all: "All types",
  pictures: "Pictures",
  pdfs: "PDFs",
  reports: "Reports (HTML)",
  text: "Text and logs",
  archives: "Archives",
  video: "Video",
} satisfies Record<AttachmentBrowseType, string>;

const TYPES: Record<string, [string, FileFamily]> = {
  png: ["PNG image", "image"],
  jpg: ["JPEG image", "image"],
  jpeg: ["JPEG image", "image"],
  gif: ["GIF image", "image"],
  webp: ["WebP image", "image"],
  bmp: ["BMP image", "image"],
  svg: ["SVG image", "image"],
  heic: ["HEIC image", "image"],
  mp3: ["MP3 audio", "audio"],
  wav: ["WAV audio", "audio"],
  ogg: ["Ogg audio", "audio"],
  m4a: ["M4A audio", "audio"],
  mp4: ["MP4 video", "video"],
  webm: ["WebM video", "video"],
  mov: ["QuickTime video", "video"],
  ogv: ["Ogg video", "video"],
  pdf: ["PDF", "pdf"],
  txt: ["Text", "text"],
  md: ["Markdown", "text"],
  log: ["Log", "text"],
  csv: ["CSV", "table"],
  json: ["JSON", "code"],
  yaml: ["YAML", "code"],
  yml: ["YAML", "code"],
  xml: ["XML", "code"],
  html: ["HTML", "code"],
  htm: ["HTML", "code"],
  har: ["HAR file", "code"],
  zip: ["ZIP archive", "archive"],
  gz: ["Gzip archive", "archive"],
  tgz: ["Gzip archive", "archive"],
  tar: ["TAR archive", "archive"],
  "7z": ["7-Zip archive", "archive"],
};

const MEDIA: Record<string, [string, FileFamily]> = {
  "image/png": ["PNG image", "image"],
  "image/jpeg": ["JPEG image", "image"],
  "image/gif": ["GIF image", "image"],
  "image/webp": ["WebP image", "image"],
  "image/bmp": ["BMP image", "image"],
  "audio/mpeg": ["MP3 audio", "audio"],
  "audio/wav": ["WAV audio", "audio"],
  "audio/ogg": ["Ogg audio", "audio"],
  "audio/mp4": ["M4A audio", "audio"],
  "video/mp4": ["MP4 video", "video"],
  "video/webm": ["WebM video", "video"],
  "video/ogg": ["Ogg video", "video"],
  "text/plain": ["Text", "text"],
};

function extension(name: string) {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
}

/** The tile's word: the extension in capitals ("HTML", "ZIP"), or "FILE" without one. */
export function extensionLabel(name: string): string {
  const ext = extension(name);
  return ext ? ext.toUpperCase() : "FILE";
}

/**
 * The file's type in human words ("PNG image", "WAV audio", "PDF") and its
 * family. The family comes from the detected media type when the core knows it,
 * else from the original name; the word comes from the name first, so a `.mov`
 * reads "QuickTime video" wherever it appears, whatever its container says.
 * Never a MIME type (shell AT-09).
 */
export function fileType(
  name: string,
  mediaType?: string | null,
): { word: string; family: FileFamily } {
  const byName = TYPES[extension(name)];
  const byMedia = mediaType ? MEDIA[mediaType] : undefined;
  const known = byMedia ?? byName;
  if (known) return { word: (byName ?? known)[0], family: known[1] };
  const ext = extension(name);
  return {
    word: ext && ext.length <= 5 ? `${ext.toUpperCase()} file` : "File",
    family: "file",
  };
}

/** Type and page count or size, shared by Files rows and contact sheets. */
export function fileCaption(file: Attachment, pages: number | null) {
  const type = fileType(file.original_filename).word.replace(/ archive$/, "");
  if (pages !== null)
    return `${type} · ${pages} ${pages === 1 ? "page" : "pages"}`;
  return file.size_bytes === null
    ? type
    : `${type} · ${formatSize(file.size_bytes)}`;
}

export function fileHomeLabel(home: AttachmentHome | null): string | null {
  if (!home) return null;
  if (home.kind === "ticket") return home.reference;
  return home.spec ? "Spec" : home.title;
}

/**
 * Where a file is used, in one or two words (P20): "Unused", "Used in 1",
 * "Used in 2", or "Kept for recovery" while older recovery drafts may still
 * hold it.
 */
export function usageWord(usage: AttachmentProtectionSummary) {
  return usageCountWord(usage.protections.length, usage.legacy_drafts_pending);
}

export function usageCountWord(count: number, recoveryPending: boolean) {
  if (count) return `Used in ${count}`;
  return recoveryPending ? "Kept for recovery" : "Unused";
}

/** A file whose bytes ticketd no longer keeps, or is about to delete. */
export function purged(file: Attachment) {
  return file.purge_state === "purged" || file.purge_state === "pending";
}

/** The one state word a row shows beside its caption, if any (P20). */
export function stateWord(file: Attachment, missing = false): string | null {
  if (file.purge_state === "purged") return "Deleted";
  if (file.purge_state === "pending") return "Deleting";
  if (file.quarantined) return "Quarantined";
  if (missing) return "Missing";
  return null;
}
