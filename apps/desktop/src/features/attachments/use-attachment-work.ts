import { useCallback, useEffect, useState } from "react";
import { useGroupFolds, usePagedGroup } from "@/components/ui/use-grouped-list";
import {
  attachments,
  type AttachmentBrowseType,
  type AttachmentCurrentWork,
} from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { applyAttachmentOpens } from "./attachment-opens";
import {
  attachmentEntryIds,
  attachmentListEntries,
} from "./attachment-list-entries";
import { ATTACHMENT_PAGE } from "./use-attachment-search";

export function useAttachmentWork(
  active: boolean,
  refresh: number,
  holdLiveChanges: boolean,
  openedHere: ReadonlyMap<string, string>,
  fileType: AttachmentBrowseType,
) {
  const incomingRevision = useWorkspaceChange();
  const [revision, setRevision] = useState(incomingRevision);
  if (!holdLiveChanges && revision !== incomingRevision)
    setRevision(incomingRevision);
  const [work, setWork] = useState<AttachmentCurrentWork | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  useEffect(() => {
    if (!active) return;
    let current = true;
    void attachments.currentWork(fileType).then(
      (result) => {
        if (!current) return;
        setWork(result);
        setFailure(null);
      },
      (reason: unknown) => {
        if (current) setFailure(describeFailure(reason, "load Current work"));
      },
    );
    return () => {
      current = false;
    };
  }, [active, refresh, revision, fileType]);

  const folds = useGroupFolds("fileGroups");
  const finishedCount = work?.finished ?? 0;
  const unusedCount = work?.unused ?? 0;
  const readFinished = useCallback(
    (offset: number) => attachments.finished(offset, fileType),
    [fileType],
  );
  const readUnused = useCallback(
    (offset: number) => attachments.unused(offset, fileType),
    [fileType],
  );
  const finishedPage = usePagedGroup({
    open: active && finishedCount > 0 && folds.isOpen("finished", false),
    readPage: readFinished,
    revision: `${revision}:${refresh}:${finishedCount}`,
    loadAction: "load Finished work",
    pageSize: ATTACHMENT_PAGE,
    total: finishedCount,
  });
  const unusedPage = usePagedGroup({
    open: active && unusedCount > 0 && folds.isOpen("unused", false),
    readPage: readUnused,
    revision: `${revision}:${refresh}:${unusedCount}`,
    loadAction: "load Unused files",
    pageSize: ATTACHMENT_PAGE,
    total: unusedCount,
  });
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
    failure,
    groups,
    folds,
    finished,
    finishedEntries,
    unused,
    unusedCount,
    finishedCount,
    visibleIds,
    visibleFiles,
  };
}
