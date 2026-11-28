import { useGroupFolds } from "@/components/ui/use-grouped-list";
import type { AttachmentBrowseType } from "@/lib/api/attachments";
import { useFilesCurrentWork, useWorkGroup } from "./file-reads";
import { applyAttachmentOpens } from "./attachment-opens";
import {
  attachmentEntryIds,
  attachmentListEntries,
} from "./attachment-list-entries";

export function useAttachmentWork(
  active: boolean,
  holdLiveChanges: boolean,
  openedHere: ReadonlyMap<string, string>,
  fileType: AttachmentBrowseType,
) {
  const read = useFilesCurrentWork(fileType, active, holdLiveChanges);
  const work = read.value ?? null;
  const folds = useGroupFolds("fileGroups");
  const finishedCount = work?.finished ?? 0;
  const unusedCount = work?.unused ?? 0;
  const currentCounts = active && read.current;
  const finishedPage = useWorkGroup(
    { fileType, group: "finished" },
    active && finishedCount > 0 && folds.isOpen("finished", false),
    holdLiveChanges,
    currentCounts ? finishedCount : undefined,
  );
  const unusedPage = useWorkGroup(
    { fileType, group: "unused" },
    active && unusedCount > 0 && folds.isOpen("unused", false),
    holdLiveChanges,
    currentCounts ? unusedCount : undefined,
  );
  const finished = {
    ...finishedPage,
    rows: applyAttachmentOpens(finishedPage.rows, openedHere),
  };
  const unused = {
    ...unusedPage,
    rows: applyAttachmentOpens(unusedPage.rows, openedHere),
  };
  const groups = (work?.groups ?? []).map((group) => {
    const id = group.plan ? `plan:${group.plan.id}` : "open-tickets";
    const files = applyAttachmentOpens(group.files, openedHere);
    return {
      ...group,
      files,
      id,
      open: folds.isOpen(id),
      entries: attachmentListEntries(files, id),
    };
  });
  const visibleFiles = [
    ...groups.flatMap((group) => (group.open ? group.files : [])),
    ...finished.rows,
    ...unused.rows,
  ];
  const finishedEntries = attachmentListEntries(finished.rows, "finished");
  const visibleIds = [
    ...groups.flatMap((group) => [
      group.id,
      ...(group.open ? attachmentEntryIds(group.entries, folds.isOpen) : []),
    ]),
    ...(finishedCount > 0
      ? ["finished", ...attachmentEntryIds(finishedEntries, folds.isOpen)]
      : []),
    ...(unusedCount > 0
      ? ["unused", ...unused.rows.map(({ attachment }) => attachment.id)]
      : []),
  ];
  return {
    work,
    failure: read.failure,
    retry: read.retry,
    groups,
    folds,
    finished,
    finishedEntries,
    unused,
    unusedCount,
    unusedTotal: currentCounts ? unusedCount : undefined,
    finishedCount,
    visibleIds,
    visibleFiles,
  };
}
