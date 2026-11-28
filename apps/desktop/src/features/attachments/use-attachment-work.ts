import { useEffect, useState } from "react";
import { useGroupFolds, usePagedGroup } from "@/components/ui/use-grouped-list";
import { attachments, type AttachmentCurrentWork } from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";
import {
  attachmentEntryIds,
  attachmentListEntries,
} from "./attachment-list-entries";
import { ATTACHMENT_PAGE } from "./use-attachment-search";

export function useAttachmentWork(
  active: boolean,
  refresh: number,
  holdLiveChanges: boolean,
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
    void attachments.currentWork().then(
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
  }, [active, refresh, revision]);

  const folds = useGroupFolds("fileGroups");
  const finishedCount = work?.finished ?? 0;
  const unusedCount = work?.unused ?? 0;
  const finished = usePagedGroup({
    open: active && finishedCount > 0 && folds.isOpen("finished", false),
    readPage: attachments.finished,
    revision: `${revision}:${refresh}:${finishedCount}`,
    loadAction: "load Finished work",
    pageSize: ATTACHMENT_PAGE,
    total: finishedCount,
  });
  const unused = usePagedGroup({
    open: active && unusedCount > 0 && folds.isOpen("unused", false),
    readPage: attachments.unused,
    revision: `${revision}:${refresh}:${unusedCount}`,
    loadAction: "load Unused files",
    pageSize: ATTACHMENT_PAGE,
    total: unusedCount,
  });
  const groups = (work?.groups ?? []).map((group) => {
    const id = group.plan ? `plan:${group.plan.id}` : "open-tickets";
    return {
      ...group,
      id,
      open: folds.isOpen(id),
      entries: attachmentListEntries(group.files, id),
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
