// The interface of the workspace reads module (ADR 0013). Views import from
// here; only this folder may import @tanstack/react-query. Test helpers are in
// "./testing" and "./fake-signal" and are imported by tests only.
export { WorkspaceReads } from "./WorkspaceReads";
export { showAnswersByFrame } from "./engine";
export { Visibility } from "./Visibility";
export { HiddenContext, useVisible } from "./visibility-context";
export {
  read,
  pagedRead,
  byOffset,
  skip,
  fillRead,
  updateRead,
  updatePagedRead,
} from "./catalog";
export type { ReadSpec, PagedReadSpec, Returned, Fill, Skip } from "./catalog";
export { useReadMany, type BatchedRead } from "./use-read-many";
export { useRead } from "./use-read";
export { useKnown } from "./use-known";
export { usePagedRead } from "./use-paged-read";
export type { PagedState } from "./use-paged-read";
export type { ReadOptions, ReadState, ReadStatus } from "./read-state";
export { withCurrent } from "./read-state";
export { useWrote } from "./use-wrote";
export { usePrime } from "./use-prime";
export { useReplaced } from "./use-replaced";
export { useChangesSeen } from "./use-changes-seen";
export {
  attachmentLinkRead,
  ticketRead,
  ticketTagVocabularyRead,
} from "./reads";
export { pollWorkspaceChanges } from "./change-signal";
export type { ChangeSignal } from "./change-signal";
/** The next value, with every part that reads the same keeping its old object. */
export { replaceEqualDeep as keepUnchanged } from "@tanstack/react-query";
