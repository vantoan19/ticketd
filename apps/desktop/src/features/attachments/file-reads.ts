import {
  attachments,
  type AttachmentBrowseRow,
  type AttachmentBrowseSort,
  type AttachmentBrowseType,
  type AttachmentContactSheetSource,
} from "@/lib/api/attachments";
import {
  byOffset,
  pagedRead,
  read,
  skip,
  usePagedRead,
  useRead,
  type PagedState,
} from "@/lib/workspace-reads";
import { ATTACHMENT_PAGE } from "./use-attachment-search";

const currentWork = read({
  key: "files-current-work",
  call: (type: AttachmentBrowseType) => attachments.currentWork(type),
  failure: "load Current work",
});

const counts = read({
  key: "file-type-counts",
  call: (quarantined: boolean) => attachments.browseCounts(quarantined),
  failure: "load file type counts",
});

const homeSet = read({
  key: "file-home-set",
  call: (anchor: string) => attachments.homeSet(anchor),
  failure: "load the file set",
});

const contactSheet = read({
  key: "file-contact-sheet",
  call: (source: AttachmentContactSheetSource) =>
    attachments.contactSheet(source),
  failure: ({ kind }) =>
    kind === "plan" ? "load the Plan's files" : "load the file set",
});

type Browse = {
  fileType: AttachmentBrowseType;
  sort: AttachmentBrowseSort;
  quarantined: boolean;
};

const browse = pagedRead({
  key: "browse-files",
  call: ({ fileType, sort, quarantined }: Browse, offset) =>
    attachments.browse(fileType, sort, quarantined, offset),
  next: byOffset<AttachmentBrowseRow>(ATTACHMENT_PAGE),
  join: (pages: readonly AttachmentBrowseRow[][]) => pages.flat(),
  failure: ({ quarantined }) =>
    quarantined ? "load Quarantine" : "load Recent files",
  more: "load more files",
});

type WorkGroup = {
  fileType: AttachmentBrowseType;
  group: "finished" | "unused";
};

const workGroup = pagedRead({
  key: "files-work-group",
  call: ({ fileType, group }: WorkGroup, offset) =>
    group === "finished"
      ? attachments.finished(offset, fileType)
      : attachments.unused(offset, fileType),
  next: byOffset<AttachmentBrowseRow>(ATTACHMENT_PAGE),
  join: (pages: readonly AttachmentBrowseRow[][]) => pages.flat(),
  failure: ({ group }) =>
    group === "finished" ? "load Finished work" : "load Unused files",
  more: "load more files",
});

export function useFilesCurrentWork(
  fileType: AttachmentBrowseType,
  active: boolean,
  defer: boolean,
) {
  return useRead(currentWork, fileType, { active, defer });
}

export function useFileTypeCounts(
  quarantined: boolean,
  active: boolean,
  defer: boolean,
) {
  return useRead(counts, quarantined, { active, defer });
}

export function useAttachmentHomeSet(anchor: string | null) {
  return useRead(homeSet, anchor ?? skip);
}

export function useAttachmentContactSheet(
  source: AttachmentContactSheetSource | null,
) {
  return useRead(
    contactSheet,
    source ? { kind: source.kind, id: source.id } : skip,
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
