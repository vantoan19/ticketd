/**
 * What Documents shows when you leave it, under the destination's one key,
 * "documents".
 *
 * - `open`: the id of the Document open in the reader, or null for the list.
 * - `title`: that Document's title, which Settings' way back names.
 * - `scroll`: how far the reader is scrolled. It belongs to `open`: it is read
 *   back only for that Document.
 */
export interface DocumentsPlace {
  open: string | null;
  title: string | null;
  scroll: number;
}

export const DOCUMENTS_PLACE_KEY = "documents";
