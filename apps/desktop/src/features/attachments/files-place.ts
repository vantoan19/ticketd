import type { Attachment, AttachmentBrowseSort } from "@/lib/api/attachments";

/**
 * What Files shows when you leave it. Files unmounts on leave, so the
 * navigation store keeps this under `attachments` (the destination) and one key, "files".
 *
 * - `view`: Current work or Recent.
 * - `search`: the open search, with `searching` saying whether the search box
 *   is open at all (it can be open and empty).
 * - `open`: the file whose preview is open, or null. Only a file's preview is
 *   kept; a contact sheet opens again from its row.
 * - `sort`: the order of Recent. The scroll offset belongs to it.
 * - `scroll`: how far the file list is scrolled.
 *
 * Settings returns to this place ("Back to login-form.html").
 */
export interface FilesPlace {
  view: "current" | "recent";
  searching: boolean;
  search: string;
  open: Attachment | null;
  sort: AttachmentBrowseSort;
  scroll: number;
}

export const FILES_PLACE_KEY = "files";

/** Where Files starts the first time it is shown. */
export const freshFilesPlace: FilesPlace = {
  view: "current",
  searching: false,
  search: "",
  open: null,
  sort: "added",
  scroll: 0,
};
