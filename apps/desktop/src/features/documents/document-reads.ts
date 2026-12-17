import type { LibraryTagFilter } from "@/lib/api/library-tag-filter";
import {
  pagedRead,
  read,
  skip,
  usePagedRead,
  useRead,
  type PagedState,
  type Skip,
} from "@/lib/workspace-reads";
import type { PagedGroupPage } from "@/components/ui/grouped-list";
import {
  documents,
  type DocumentSearchResult,
  type DocumentSummary,
} from "./api";

export const DOCUMENT_PAGE = 50;

type DocumentPage<T extends DocumentSummary = DocumentSummary> = {
  rows: T[];
  nextOffset: number | null;
};

type ScopeArgs = {
  includeSupport: boolean;
  tagFilter: LibraryTagFilter | undefined;
};

type TagArgs = {
  tagFilter: LibraryTagFilter | undefined;
};

type SortedArgs = ScopeArgs & {
  sort: "updated" | "title";
};

type WorkGroupArgs = ScopeArgs & {
  group: "finished" | "unlinked";
};

type SearchArgs = ScopeArgs & {
  query: string;
};

async function documentPageAt<T extends DocumentSummary>(
  result: Promise<T[]>,
  offset: number,
): Promise<DocumentPage<T>> {
  const rows = await result;
  return {
    rows,
    nextOffset: rows.length >= DOCUMENT_PAGE ? offset + DOCUMENT_PAGE : null,
  };
}

function joinDocumentPages<T extends DocumentSummary>(
  pages: readonly DocumentPage<T>[],
): T[] {
  return [
    ...new Map(
      pages.flatMap(({ rows }) =>
        rows.map((row) => [row.id, row] as const),
      ),
    ).values(),
  ];
}

const currentWork = read({
  key: "documents-current-work",
  call: ({ includeSupport, tagFilter }: ScopeArgs) =>
    documents.currentWork(includeSupport, tagFilter),
  failure: "load Current work",
});

const pins = pagedRead({
  key: "documents-pins",
  call: ({ tagFilter }: TagArgs, offset) =>
    documentPageAt(documents.pins(offset, tagFilter), offset),
  next: (page: DocumentPage) => page.nextOffset,
  join: joinDocumentPages,
  failure: "load Pinned Documents",
  more: "load more pinned Documents",
});

const recent = pagedRead({
  key: "documents-recent",
  call: ({ includeSupport, tagFilter }: ScopeArgs, offset) =>
    documentPageAt(documents.recent(offset, includeSupport, tagFilter), offset),
  next: (page: DocumentPage) => page.nextOffset,
  join: joinDocumentPages,
  failure: "load Recent Documents",
  more: "load more recent Documents",
});

const all = pagedRead({
  key: "documents-all",
  call: ({ sort, includeSupport, tagFilter }: SortedArgs, offset) =>
    documentPageAt(
      (sort === "title" ? documents.byTitle : documents.all)(
        offset,
        includeSupport,
        tagFilter,
      ),
      offset,
    ),
  next: (page: DocumentPage) => page.nextOffset,
  join: joinDocumentPages,
  failure: "load Documents",
  more: "load more Documents",
});

const workGroup = pagedRead({
  key: "documents-work-group",
  call: ({ group, includeSupport, tagFilter }: WorkGroupArgs, offset) =>
    documentPageAt(
      documents[group](offset, includeSupport, tagFilter),
      offset,
    ),
  next: (page: DocumentPage) => page.nextOffset,
  join: joinDocumentPages,
  failure: ({ group }) =>
    group === "finished"
      ? "load Finished work"
      : "load Documents with no Plan or ticket",
  more: "load more Documents",
});

const trash = pagedRead({
  key: "documents-trash",
  call: ({ tagFilter }: TagArgs, offset) =>
    documentPageAt(documents.trash(offset, tagFilter), offset),
  next: (page: DocumentPage) => page.nextOffset,
  join: joinDocumentPages,
  failure: "load Trash",
  more: "load more Documents in Trash",
});

const search = pagedRead({
  key: "documents-search",
  call: ({ query, includeSupport, tagFilter }: SearchArgs, offset) =>
    documentPageAt(
      documents.search(query, null, offset, includeSupport, tagFilter),
      offset,
    ),
  next: (page: DocumentPage<DocumentSearchResult>) => page.nextOffset,
  join: joinDocumentPages,
  failure: "search Documents",
  more: "load more search results",
});

const searchHidden = read({
  key: "documents-search-hidden",
  call: ({
    query,
    tagFilter,
  }: {
    query: string;
    tagFilter: LibraryTagFilter | undefined;
  }) =>
    documents
      .search(query, null, 0, true, tagFilter)
      .then((rows) => rows.length > 0),
  failure: "search hidden update details",
});

/** Shared read of the Documents `Current work` overview. */
export function useDocumentWork(
  includeSupport: boolean,
  tagFilter: LibraryTagFilter | undefined,
  active: boolean,
  defer: boolean,
) {
  return useRead(currentWork, { includeSupport, tagFilter }, { active, defer });
}

/** Shared paged read of Pinned Documents. */
export function useDocumentPins(
  tagFilter: LibraryTagFilter | undefined,
  active: boolean,
  defer: boolean,
) {
  return usePagedRead(pins, { tagFilter }, { active, defer });
}

/** Shared paged read of Recently opened Documents. */
export function useDocumentRecent(
  includeSupport: boolean,
  tagFilter: LibraryTagFilter | undefined,
  active: boolean,
  defer: boolean,
) {
  return usePagedRead(recent, { includeSupport, tagFilter }, { active, defer });
}

/** Shared paged read of Documents sorted by update time or title. */
export function useDocumentAll(
  sort: "updated" | "title",
  includeSupport: boolean,
  tagFilter: LibraryTagFilter | undefined,
  active: boolean,
  defer: boolean,
) {
  return usePagedRead(
    all,
    { sort, includeSupport, tagFilter },
    { active, defer },
  );
}

/** Shared paged read of one `Current work` fold (`finished` or `unlinked`). */
export function useDocumentWorkGroup(
  args: WorkGroupArgs,
  open: boolean,
  defer: boolean,
  total: number | undefined,
): PagedGroupPage<DocumentSummary> {
  return documentPage(
    usePagedRead(workGroup, args, { active: open, defer }),
    open,
    total,
  );
}

/** Shared paged read of Documents in Trash. */
export function useDocumentTrash(
  tagFilter: LibraryTagFilter | undefined,
  active: boolean,
  defer: boolean,
) {
  return usePagedRead(trash, { tagFilter }, { active, defer });
}

/**
 * Shared paged read of Documents full-text search results. Retains previously
 * answered results across query typing so the list stays steady until new hits settle.
 */
export function useDocumentSearch(
  args: SearchArgs | Skip,
  active: boolean,
  defer: boolean,
) {
  return usePagedRead(search, args, {
    active,
    defer,
    keepPreviousData: args !== skip,
  });
}

/** Probes whether hidden update details match a zero-result search query. */
export function useDocumentSearchHidden(
  args: { query: string; tagFilter: LibraryTagFilter | undefined } | Skip,
  active: boolean,
  defer: boolean,
) {
  return useRead(searchHidden, args, { active, defer });
}

function documentPage(
  page: PagedState<DocumentSummary[]>,
  open: boolean,
  total: number | undefined,
): PagedGroupPage<DocumentSummary> {
  const rows = open ? (page.value ?? []) : [];
  const remaining = (total ?? 0) - rows.length;
  return {
    open,
    rows,
    loaded: page.value !== undefined,
    failure: page.failure,
    retry: page.retry,
    showMore: page.showMore,
    loadingMore: page.loadingMore,
    retainOnFailure: true,
    more: page.more
      ? remaining > 0
        ? Math.min(DOCUMENT_PAGE, remaining)
        : DOCUMENT_PAGE
      : 0,
  };
}
