/** What a File's preview can hold pinned places in. */
import { SVG_LIMIT } from "./SvgStage";
import type { Preview } from "./use-attachment-preview";

/** Whether the stage draws the File's text as a picture instead. */
export function drawnFromSvg({ info, file }: Pick<Preview, "info" | "file">) {
  return (
    !!info?.text &&
    !info.text.partial &&
    info.text.total_bytes <= SVG_LIMIT &&
    /\.svg$/i.test(file?.original_filename ?? "")
  );
}

/** Whether the stage draws the File as a picture, which can hold a pinned region. */
export function showsPicture(preview: Pick<Preview, "info" | "file">) {
  const { info } = preview;
  return (
    (info?.status === "available" && !!info.media_type?.startsWith("image/")) ||
    drawnFromSvg(preview)
  );
}

/**
 * What kind of places the stage's preview can hold, beyond a picture's regions. The
 * core calls only pictures, sound and video available: a PDF or a page is flagged on
 * a File that is otherwise unsupported.
 */
export function previewPlaces({ info }: Pick<Preview, "info">) {
  if (info?.pdf) return "pdf";
  if (info?.html || info?.html_bundle || info?.html_bundle_pending)
    return "html";
  return info?.status === "available" &&
    /^(audio|video)\//.test(info.media_type ?? "")
    ? "media"
    : null;
}
