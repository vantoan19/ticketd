import type { LibraryTagFilter } from "@/lib/api/library-tag-filter";
import { useEffect, useState } from "react";
import {
  attachments,
  type AttachmentFilesSearch,
  type AttachmentBrowseType,
  type AttachmentState,
  type AttachmentSearchResult,
} from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useVisible } from "@/lib/workspace-reads";

/** Typing settles this long before the search is sent. */
const SEARCH_DELAY_MS = 150;
/** How many files one "Show 50 more" adds. */
export const ATTACHMENT_PAGE = 50;

/**
 * A pasted ticketd link ("<ticketd://attachment/{workspace}/{id}>") searches
 * for its file's id, which the core matches; anything else is searched as typed.
 */
export function searchTerm(search: string) {
  const link = /ticketd:\/\/attachment\/[^/\s>]+\/([^/\s>]+)/i.exec(search);
  return link?.[1] ? decodeURIComponent(link[1]) : search;
}

/**
 * Searches the attachment library, `limit` files from the top ("Show 50 more"
 * raises it). The rows of the last answer stay while a new search is out, so
 * typing does not blank the list: `loading` is true only before the first
 * answer, and `pending` while a newer one is on its way. `answered` is the
 * query the rows answer, for "No files match …"; `more` says the source may
 * hold files past the limit.
 */
export function useAttachmentSearch(
  search: string,
  state: AttachmentState,
  ticket: string | null,
  limit: number = ATTACHMENT_PAGE,
  refresh = 0,
  holdLiveChanges = false,
  enabled = true,
  searchWork = false,
  fileType: AttachmentBrowseType = "all",
  tagFilter?: LibraryTagFilter,
) {
  const visible = useVisible();
  const follow = enabled && visible;
  const incomingRevision = useWorkspaceChange(follow);
  const [revision, setRevision] = useState(incomingRevision);
  // Explicit search/filter/retry still answers immediately. Only unrelated live
  // refreshes wait until the person leaves the navigator and its focused rows.
  if (follow && !holdLiveChanges && revision !== incomingRevision)
    setRevision(incomingRevision);
  const [query, setQuery] = useState(search);
  useEffect(() => {
    if (query === search) return;
    const timer = window.setTimeout(() => setQuery(search), SEARCH_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [query, search]);
  const criteria = JSON.stringify([state, fileType, tagFilter]);
  const key = JSON.stringify([
    query,
    criteria,
    ticket,
    limit,
    revision,
    refresh,
    searchWork,
  ]);
  const [result, setResult] = useState<{
    files: AttachmentSearchResult[];
    matches: AttachmentFilesSearch | null;
    key: string | null;
    answered: { search: string; criteria: string; limit: number };
    known: boolean;
    error: FailureDescription | null;
  }>({
    files: [],
    matches: null,
    key: null,
    known: false,
    answered: { search, criteria, limit },
    error: null,
  });
  useEffect(() => {
    if (!enabled) return;
    let current = true;
    const answered = { search: query, criteria, limit };
    const term = searchTerm(query).trim();
    // A pasted link still finds its stable ID and can reach quarantined files.
    const request =
      searchWork &&
      term !== "" &&
      term === query.trim() &&
      state !== "quarantined"
        ? attachments
            .searchFiles(term, state, limit, fileType, tagFilter)
            .then((matches) => ({
              files: [],
              matches,
            }))
        : attachments
            .search(
              { search: term, state, ticket, offset: 0, limit },
              fileType,
              tagFilter,
            )
            .then((files) => ({ files, matches: null }));
    void request.then(
      (answer) => {
        if (current)
          setResult({ ...answer, key, answered, known: true, error: null });
      },
      (reason: unknown) => {
        if (current)
          setResult((previous) => ({
            ...previous,
            ...(previous.answered.criteria === criteria
              ? {}
              : { answered, files: [], matches: null, known: false }),
            key,
            error: describeFailure(reason, "load files"),
          }));
      },
    );
    return () => {
      current = false;
    };
  }, [
    query,
    state,
    ticket,
    limit,
    key,
    enabled,
    searchWork,
    fileType,
    tagFilter,
    criteria,
  ]);
  const sameCriteria = result.answered.criteria === criteria;
  const matches = searchWork && sameCriteria ? result.matches : null;
  return {
    files: sameCriteria ? result.files : [],
    matches,
    known: sameCriteria && result.known,
    error: sameCriteria ? result.error : null,
    answered: result.answered,
    loading: !sameCriteria || result.key === null,
    pending: result.key !== key || query !== search,
    more: matches
      ? matches.names.length < matches.names_count ||
        matches.homes.reduce((count, home) => count + home.files.length, 0) <
          matches.work_count
      : sameCriteria && result.files.length >= result.answered.limit,
  };
}
