/** What a File's preview can hold pinned places in. */
import type { Preview } from "./use-attachment-preview";

/** Whether the stage draws the File as a picture, which can hold a pinned region. */
export function showsPicture({ info, file }: Preview) {
  return (
    info?.status === "available" &&
    (info.media_type?.startsWith("image/") === true ||
      (!!info.text && /\.svg$/i.test(file?.original_filename ?? "")))
  );
}

/** What kind of places the stage's preview can hold, beyond a picture's regions. */
export function previewPlaces({ info }: Preview) {
  if (info?.status !== "available") return null;
  if (info.pdf) return "pdf";
  if (/^(audio|video)\//.test(info.media_type ?? "")) return "media";
  return info.html || info.html_bundle || info.html_bundle_pending
    ? "html"
    : null;
}
