import { useEffect, useLayoutEffect, useState } from "react";
import { attachments, type AttachmentBrowseRow } from "@/lib/api/attachments";

const listeners = new Set<(id: string, openedAt: string) => void>();

/** Only the shared preview body records a visit once it has a file to show. */
export function useRecordAttachmentOpen(
  workspace: string,
  id: string | undefined,
) {
  useEffect(() => {
    if (!workspace || !id) return;
    void attachments.recordOpen(workspace, id).then(
      (openedAt) => {
        for (const listener of listeners) listener(id, openedAt);
      },
      // A failed history write still leaves the preview usable.
      () => {},
    );
  }, [workspace, id]);
}

/** Opens after the list mounted update its rows without replacing loaded pages or folds. */
export function useAttachmentOpenTimes(): ReadonlyMap<string, string> {
  const [openedHere, setOpenedHere] = useState(() => new Map<string, string>());
  useLayoutEffect(() => {
    const onOpen = (id: string, openedAt: string) =>
      setOpenedHere((previous) =>
        openedAt > (previous.get(id) ?? "")
          ? new Map(previous).set(id, openedAt)
          : previous,
      );
    listeners.add(onOpen);
    return () => {
      listeners.delete(onOpen);
    };
  }, []);
  return openedHere;
}

export function applyAttachmentOpens<
  Row extends Pick<
    AttachmentBrowseRow,
    "attachment" | "opened" | "last_opened_at"
  >,
>(rows: Row[], openedHere: ReadonlyMap<string, string>) {
  if (openedHere.size === 0) return rows;
  return rows.map((row) => {
    const openedAt = openedHere.get(row.attachment.id);
    return openedAt && openedAt > (row.last_opened_at ?? "")
      ? { ...row, opened: true, last_opened_at: openedAt }
      : row;
  });
}
