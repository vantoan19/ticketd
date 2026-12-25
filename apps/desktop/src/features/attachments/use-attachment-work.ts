import { useCallback, useMemo, useState } from "react";
import type { LibraryTagFilter } from "@/lib/api/library-tag-filter";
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
  tagFilter: LibraryTagFilter | undefined,
  groupedByTag: boolean,
  contactSetActive: boolean,
) {
  const folds = useGroupFolds("fileGroups");
  const foldedGroups =
    groupedByTag || contactSetActive
      ? []
      : Object.keys(folds.groups)
          .filter((id) => !folds.isOpen(id))
          .sort()
          .flatMap<string | null>((id) =>
            id === "open-tickets"
              ? [null]
              : id.startsWith("plan:")
                ? [id.slice("plan:".length)]
                : [],
          );
  const read = useFilesCurrentWork(
    fileType,
    active,
    holdLiveChanges,
    tagFilter,
    groupedByTag,
    foldedGroups,
  );
  const work = read.value ?? null;
  const [renderedMembers, setRenderedMembers] = useState(
    () => new Map<string, readonly string[]>(),
  );
  const onStackMembers = useCallback(
    (stack: string, members?: readonly string[]) => {
      setRenderedMembers((previous) => {
        if (!members && !previous.has(stack)) return previous;
        const next = new Map(previous);
        if (members) next.set(stack, members);
        else next.delete(stack);
        return next;
      });
    },
    [],
  );
  const finishedCount = work?.finished ?? 0;
  const unusedCount = work?.unused ?? 0;
  const currentCounts = active && read.current;
  const finishedPage = useWorkGroup(
    { fileType, group: "finished", tagFilter },
    active &&
      finishedCount > 0 &&
      (groupedByTag || folds.isOpen("finished", false)),
    holdLiveChanges,
    currentCounts ? finishedCount : undefined,
  );
  const unusedPage = useWorkGroup(
    { fileType, group: "unused", tagFilter },
    active &&
      unusedCount > 0 &&
      (groupedByTag || folds.isOpen("unused", false)),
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
  const filtered = Boolean(tagFilter || fileType !== "all");
  // The same objects until the work changes, so rows can skip a redraw.
  const contents = useMemo(
    () =>
      (work?.groups ?? []).map((group) => {
        const id = group.plan ? `plan:${group.plan.id}` : "open-tickets";
        const files = applyAttachmentOpens(group.files, openedHere);
        const entries = attachmentListEntries(
          files,
          id,
          group.stacks.map((stack) => ({
            ...stack,
            filtered,
            unread: stack.members.some(
              ({ id, unread }) => unread && !openedHere.has(id),
            ),
          })),
        );
        return {
          ...group,
          files,
          id,
          count:
            group.folded_count ??
            entries.reduce(
              (count, entry) =>
                count +
                ("id" in entry
                  ? entry.compact
                    ? entry.compact.members.length
                    : entry.files.length
                  : 1),
              0,
            ),
          entries,
        };
      }),
    [work, openedHere, filtered],
  );
  const groups = contents.map((group) => ({
    ...group,
    open: folds.isOpen(group.id),
  }));
  const visibleFiles = [
    ...groups.flatMap((group) => (group.open ? group.files : [])),
    ...finished.rows,
    ...unused.rows,
  ];
  const finishedEntries = attachmentListEntries(finished.rows, "finished");
  const visibleIds = [
    ...groups.flatMap((group) => [
      group.id,
      ...(group.open
        ? attachmentEntryIds(group.entries, folds.isOpen, renderedMembers)
        : []),
    ]),
    ...(finishedCount > 0
      ? [
          "finished",
          ...(finished.open
            ? attachmentEntryIds(finishedEntries, folds.isOpen)
            : []),
        ]
      : []),
    ...(unusedCount > 0
      ? [
          "unused",
          ...(unused.open
            ? unused.rows.map(({ attachment }) => attachment.id)
            : []),
        ]
      : []),
  ];
  return {
    work,
    isCurrent: currentCounts,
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
    onStackMembers,
    visibleFiles,
  };
}
