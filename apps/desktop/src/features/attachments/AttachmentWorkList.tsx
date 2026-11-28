import { useEffect, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { GroupHeader, PagedGroupBody } from "@/components/ui/grouped-list";
import {
  useGroupFolds,
  usePagedGroup,
  type GroupedListItemProps,
} from "@/components/ui/use-grouped-list";
import {
  attachments,
  type AttachmentBrowseRow,
  type AttachmentCurrentWork,
} from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { formatSize } from "./format-size";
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
        if (current)
          setFailure(describeFailure(reason, "load Current work"));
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
    return { ...group, id, open: folds.isOpen(id) };
  });
  const visibleFiles = [
    ...groups.flatMap((group) => (group.open ? group.files : [])),
    ...finished.rows,
    ...unused.rows,
  ];
  const visibleIds = [
    ...groups.flatMap((group) => [
      group.id,
      ...(group.open ? group.files.map(({ attachment }) => attachment.id) : []),
    ]),
    ...(finishedCount > 0
      ? ["finished", ...finished.rows.map(({ attachment }) => attachment.id)]
      : []),
    ...(unusedCount > 0
      ? ["unused", ...unused.rows.map(({ attachment }) => attachment.id)]
      : []),
  ];
  return {
    work,
    failure,
    groups,
    setOpen: folds.setOpen,
    finished,
    unused,
    unusedCount,
    finishedCount,
    visibleIds,
    visibleFiles,
  };
}

export function AttachmentWorkList({
  view,
  item,
  renderRow,
  onCleanup,
}: {
  view: ReturnType<typeof useAttachmentWork>;
  item: (id: string) => GroupedListItemProps;
  renderRow: (row: AttachmentBrowseRow) => ReactNode;
  onCleanup: () => void;
}) {
  const renderRows = (rows: AttachmentBrowseRow[], label: string) => (
    <ul className="attachment-rows" aria-label={label}>
      {rows.map(renderRow)}
    </ul>
  );
  return (
    <>
      {view.groups.map(({ plan, id, open, files }) => {
        const label = plan?.name ?? "Open tickets";
        return (
          <section key={id}>
            <GroupHeader
              label={label}
              count={files.length}
              open={open}
              onOpenChange={(next) => view.setOpen(id, next)}
              roving={item(id)}
              foldShortcut="attachments-fold"
            />
            {open && renderRows(files, label)}
          </section>
        );
      })}
      {view.finishedCount > 0 && (
        <section>
          <GroupHeader
            label="Finished work"
            count={view.finishedCount}
            open={view.finished.open}
            onOpenChange={(next) => view.setOpen("finished", next)}
            roving={item("finished")}
            foldShortcut="attachments-fold"
          />
          <PagedGroupBody
            page={view.finished}
            loadingText="Loading Finished work…"
            noun="files"
          >
            {(rows) => renderRows(rows, "Finished work")}
          </PagedGroupBody>
        </section>
      )}
      {view.unusedCount > 0 && (
        <section>
          <GroupHeader
            label={`Unused · ${formatSize(view.work?.unused_size_bytes ?? 0)}`}
            count={view.unusedCount}
            open={view.unused.open}
            onOpenChange={(next) => view.setOpen("unused", next)}
            roving={item("unused")}
            foldShortcut="attachments-fold"
          />
          {view.unused.open && (
            <div className="attachment-group-action">
              <Button size="sm" variant="ghost" onClick={onCleanup}>
                Clean up…
              </Button>
            </div>
          )}
          <PagedGroupBody
            page={view.unused}
            loadingText="Loading Unused files…"
            noun="files"
          >
            {(rows) => renderRows(rows, "Unused files")}
          </PagedGroupBody>
        </section>
      )}
    </>
  );
}
