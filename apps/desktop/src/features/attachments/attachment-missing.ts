import { useEffect, useState } from "react";
import {
  type BatchedRead,
  useReadMany,
  useVisible,
} from "@/lib/workspace-reads";
import { useWorkspaceScope } from "@/lib/workspace-change";
import { attachments, type Attachment } from "@/lib/api/attachments";
import { purged } from "./file-words";
import { cardWorkspace, readCardPreview } from "./card-preview";

const missingRead: BatchedRead<true> = {
  kind: "read",
  key: "missing-files",
  limit: 100,
  call: async (ids) =>
    new Map((await attachments.missing(ids)).map((id) => [id, true])),
  failure: "check whether the file is on this computer",
};

const keepsCopy = (file: Attachment) =>
  file.kind === "local_snapshot" && !file.quarantined && !purged(file);

/**
 * Whether a list row's stored copy is gone from this computer. The check reads the disk
 * for each file, so only rows that come into view ask, together in one call.
 */
export function useRowMissing(file: Attachment, shouldRead: boolean): boolean {
  const ids = shouldRead && keepsCopy(file) ? [file.id] : [];
  return useReadMany(missingRead, ids).value(file.id) === true;
}

/**
 * Whether a kept local file's stored copy is gone from this computer, for the
 * card's "Missing" caption. A probe waits for fresh storage facts, and the
 * last answer can still be shown for the same local payload during a refresh.
 */
export function useMissing(
  file: Attachment,
  available: boolean,
  shouldRead: boolean,
): boolean {
  const scope = useWorkspaceScope();
  const visible = useVisible();
  const asks = keepsCopy(file);
  const { id, locator } = file;
  const [found, setFound] = useState<{
    scope: symbol;
    id: string;
    locator: string;
    missing: boolean;
  } | null>(null);
  useEffect(() => {
    if (!visible || !available || !shouldRead || !asks) return;
    let current = true;
    void (async () => {
      const workspace = await cardWorkspace();
      const info = await readCardPreview(workspace, id, locator);
      if (current)
        setFound({
          scope,
          id,
          locator,
          missing: info.status === "missing" || info.status === "incomplete",
        });
    })().catch(() => {});
    return () => {
      current = false;
    };
  }, [scope, visible, available, shouldRead, asks, id, locator]);
  return (
    available &&
    asks &&
    found?.scope === scope &&
    found.id === id &&
    found.locator === locator &&
    found.missing
  );
}
