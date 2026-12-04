import type {
  Attachment,
  AttachmentBrowseSort,
  AttachmentBrowseType,
} from "@/lib/api/attachments";
import type { LibraryTagFilter } from "@/lib/api/library-tag-filter";
import type { AttachmentStack } from "./attachment-list-entries";
import { ATTACHMENT_PAGE } from "./use-attachment-search";

/** Navigation context for a file opened from a stack preview. */
export interface FilesOpenContactSet {
  source: AttachmentStack["source"];
  ids?: readonly string[];
  navigatorFilters?: string;
}

/**
 * What Files shows when you leave it. Files unmounts on leave, so the
 * navigation store keeps this under `attachments` (the destination) and one key, "files".
 *
 * - `view`: Current work or Recent.
 * - `search`: the open search, with `searching` saying whether the search box
 *   is open at all (it can be open and empty).
 * - `open`: the file whose preview is open, or null. Only a file's preview is
 *   kept; a contact sheet opens again from its row.
 * - `openContactSet`: the filtered stack set for `open`, so Previous/Next survive a detour.
 * - `sort`: the order of Recent. The scroll offset belongs to it.
 * - `fileType`, `tagFilter`, `groupedByTag` and `quarantined`: the filters and
 *   list mode. The scroll offset only means something over the same rows, so
 *   they are restored with it.
 * - `limit`: how many search results were loaded. A search pages by count, and
 *   the offset can lie past the first page.
 * - `browsePages`: how many Recent/Quarantine browse pages were loaded so a
 *   remembered scroll offset stays reachable even if the shared read cache evicts pages.
 * - `scroll`: how far the file list is scrolled.
 *
 * Settings returns to this place ("Back to login-form.html").
 */
export interface FilesPlace {
  view: "current" | "recent";
  searching: boolean;
  search: string;
  open: Attachment | null;
  openOpeningRow?: string;
  openStackId?: string;
  openContactSet?: FilesOpenContactSet;
  sort: AttachmentBrowseSort;
  fileType: AttachmentBrowseType;
  tagFilter?: LibraryTagFilter;
  groupedByTag: boolean;
  quarantined: boolean;
  limit: number;
  browsePages?: number;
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
  fileType: "all",
  groupedByTag: false,
  quarantined: false,
  limit: ATTACHMENT_PAGE,
  scroll: 0,
};
