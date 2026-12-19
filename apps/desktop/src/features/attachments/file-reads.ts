import type { LibraryTagFilter } from "@/lib/api/library-tag-filter";
import {
  attachments,
  type AttachmentBrowseRow,
  type AttachmentBrowseSort,
  type AttachmentBrowseType,
  type AttachmentContactSheetSource,
} from "@/lib/api/attachments";
import {
  pagedRead,
  read,
  skip,
  usePagedRead,
  useRead,
  type PagedState,
} from "@/lib/workspace-reads";
import { ATTACHMENT_PAGE } from "./use-attachment-search";

export const attachmentVersionPreviewRead = read({
  key: "file-version-preview",
  call: ({ workspace, target }: { workspace: string; target: string }) =>
    attachments.preview(workspace, target),
  failure: "read this version",
});

const currentWork = read({
  key: "files-current-work",
  call: ({
    fileType,
    tagFilter,
    includeStackMembers,
  }: {
    fileType: AttachmentBrowseType;
    tagFilter: LibraryTagFilter | undefined;
    includeStackMembers: boolean;
  }) => attachments.currentWork(fileType, tagFilter, includeStackMembers),
  failure: "load Current work",
});

const counts = read({
  key: "file-type-counts",
  call: ({
    quarantined,
    tagFilter,
  }: {
    quarantined: boolean;
    tagFilter: LibraryTagFilter | undefined;
  }) => attachments.browseCounts(quarantined, tagFilter),
  failure: "load file type counts",
});

const homeSet = read({
  key: "file-home-set",
  call: (anchor: string) => attachments.homeSet(anchor),
  failure: "load the file set",
});

const contactSheet = read({
  key: "file-contact-sheet",
  call: ({
    source,
    members,
  }: {
    source: AttachmentContactSheetSource;
    members: readonly string[] | undefined;
  }) => attachments.contactSheet(source, members),
  failure: ({ source }) =>
    source.kind === "plan" ? "load the Plan's files" : "load the file set",
});

type Browse = {
  fileType: AttachmentBrowseType;
  sort: AttachmentBrowseSort;
  quarantined: boolean;
  tagFilter: LibraryTagFilter | undefined;
};

type FilePage = { rows: AttachmentBrowseRow[]; next_offset: number | null };

async function filePageAt(
  read: Promise<AttachmentBrowseRow[]>,
  offset: number,
): Promise<FilePage> {
  const rows = await read;
  return {
    rows,
    next_offset:
      rows.length === ATTACHMENT_PAGE ? offset + ATTACHMENT_PAGE : null,
  };
}

function joinFilePages(pages: readonly FilePage[]) {
  return [
    ...new Map(
      pages.flatMap(({ rows }) =>
        rows.map((row) => [row.attachment.id, row] as const),
      ),
    ).values(),
  ];
}

const browse = pagedRead({
  key: "browse-files",
  call: ({ fileType, sort, quarantined, tagFilter }: Browse, offset) =>
    !quarantined && sort === "added" && (tagFilter || fileType !== "all")
      ? attachments.stackPage("recent", fileType, offset, tagFilter)
      : filePageAt(
          attachments.browse(fileType, sort, quarantined, offset, tagFilter),
          offset,
        ),
  next: (page: FilePage) => page.next_offset,
  join: joinFilePages,
  failure: ({ quarantined }) =>
    quarantined ? "load Quarantine" : "load Recent files",
  more: "load more files",
});

type WorkGroup = {
  fileType: AttachmentBrowseType;
  group: "finished" | "unused";
  tagFilter: LibraryTagFilter | undefined;
};

const workGroup = pagedRead({
  key: "files-work-group",
  call: ({ fileType, group, tagFilter }: WorkGroup, offset) =>
    group === "finished" && (tagFilter || fileType !== "all")
      ? attachments.stackPage("finished", fileType, offset, tagFilter)
      : filePageAt(attachments[group](offset, fileType, tagFilter), offset),
  next: (page: FilePage) => page.next_offset,
  join: joinFilePages,
  failure: ({ group }) =>
    group === "finished" ? "load Finished work" : "load Unused files",
  more: "load more files",
});

export function useFilesCurrentWork(
  fileType: AttachmentBrowseType,
  active: boolean,
  defer: boolean,
  tagFilter: LibraryTagFilter | undefined,
  includeStackMembers: boolean,
) {
  return useRead(
    currentWork,
    { fileType, tagFilter, includeStackMembers },
    { active, defer },
  );
}

export function useFileTypeCounts(
  quarantined: boolean,
  active: boolean,
  defer: boolean,
  tagFilter: LibraryTagFilter | undefined,
) {
  return useRead(counts, { quarantined, tagFilter }, { active, defer });
}

export function useAttachmentHomeSet(anchor: string | null) {
  return useRead(homeSet, anchor ?? skip);
}

export function useAttachmentContactSheet(
  source: AttachmentContactSheetSource | null,
  members?: readonly string[],
  defer = false,
) {
  return useRead(
    contactSheet,
    source ? { source: { kind: source.kind, id: source.id }, members } : skip,
    { defer },
  );
}

export function useBrowseFiles(
  args: Browse,
  open: boolean,
  defer: boolean,
  total?: number,
) {
  const page = usePagedRead(browse, args, { active: open, defer });
  return { ...filePage(page, open, total), refresh: page.refresh };
}

export function useWorkGroup(
  args: WorkGroup,
  open: boolean,
  defer: boolean,
  total: number | undefined,
) {
  return filePage(
    usePagedRead(workGroup, args, { active: open, defer }),
    open,
    total,
  );
}

function filePage(
  page: PagedState<AttachmentBrowseRow[]>,
  open: boolean,
  total: number | undefined,
) {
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
    // A separately read total can lag behind a full page. It only labels the
    // next page when it accounts for files beyond the rows already loaded.
    more: page.more
      ? remaining > 0
        ? Math.min(ATTACHMENT_PAGE, remaining)
        : ATTACHMENT_PAGE
      : 0,
  };
}
