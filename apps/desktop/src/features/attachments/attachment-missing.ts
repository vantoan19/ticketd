import { useEffect, useState } from "react";
import { useVisible } from "@/lib/workspace-reads";
import { useWorkspaceScope } from "@/lib/workspace-change";
import type { Attachment } from "@/lib/api/attachments";
import { purged } from "./file-words";
import { cardWorkspace, readCardPreview } from "./card-preview";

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
  const asks =
    file.kind === "local_snapshot" && !file.quarantined && !purged(file);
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
