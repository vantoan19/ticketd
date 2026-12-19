import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { attachments, type AttachmentRevision } from "@/lib/api/attachments";
import { describeFailure } from "@/lib/api/describe-failure";
import { syncApi } from "@/lib/sync-api";
import { useWorkspaceScope } from "@/lib/workspace-change";
import { skip, useRead, useVisible, useWrote } from "@/lib/workspace-reads";
import { attachmentVersionPreviewRead } from "./file-reads";
import type { Preview } from "./use-attachment-preview";

export function useHistoricalPreview(
  preview: Preview,
  selection: AttachmentRevision | undefined,
  active = true,
) {
  const scope = useWorkspaceScope();
  const visible = useVisible() && active;
  const id = preview.file?.id;
  const workspace = preview.workspace;
  const [attempt, setAttempt] = useState(0);
  const [mediaError, setMediaError] = useState<{
    scope: symbol;
    key: string;
  }>();
  const autoFetched = useRef(new Set<string>());
  const [fetching, setFetching] = useState<{ scope: symbol; target: string }>();
  const [downloadError, setDownloadError] = useState<{
    scope: symbol;
    target: string;
    failure: ReturnType<typeof describeFailure>;
  }>();
  const revision = selection?.id;
  const pinned = revision !== undefined && revision === preview.pinned?.id;
  const target = id && revision ? `${id}~${revision}` : undefined;
  const read = useRead(
    attachmentVersionPreviewRead,
    target && workspace ? { workspace, target } : skip,
    { active },
  );
  const wrote = useWrote();
  const info = read.value;
  const missing = info?.status === "missing" || info?.status === "incomplete";
  const canDownload = visible && read.current && missing && pinned;
  useLayoutEffect(() => {
    autoFetched.current.clear();
  }, [scope]);
  useEffect(() => {
    if (
      !canDownload ||
      !id ||
      !revision ||
      !target ||
      autoFetched.current.has(target)
    )
      return;
    let active = true;
    setFetching({ scope, target });
    void (async () => {
      const settings = await syncApi.settings();
      if (!active) return;
      autoFetched.current.add(target);
      if (settings.attachment_download !== "on_open") return;
      await attachments.downloadRevision(id, revision);
      await wrote();
    })()
      .catch((reason: unknown) => {
        if (active)
          setDownloadError({
            scope,
            target,
            failure: describeFailure(reason, "download this version"),
          });
      })
      .finally(() => {
        if (active) setFetching(undefined);
      });
    return () => {
      active = false;
      setFetching((current) =>
        current?.scope === scope && current.target === target
          ? undefined
          : current,
      );
    };
  }, [canDownload, id, revision, target, scope, wrote]);
  const snapshot = info?.attachment ?? preview.file;
  const filename = selection?.filename;
  const file = useMemo(
    () =>
      snapshot && target && filename
        ? { ...snapshot, id: target, original_filename: filename }
        : null,
    [snapshot, target, filename],
  );
  function reload() {
    setAttempt((count) => count + 1);
    void read.retry();
  }
  const downloadVersion =
    id && revision
      ? () =>
          preview.action("download this version", async () => {
            setDownloadError(undefined);
            await attachments.downloadRevision(id, revision);
            await wrote();
          })
      : undefined;
  if (!file) return { ...preview, downloadVersion };
  const mediaKey = `${target}/${info?.attachment.locator ?? ""}/${attempt}`;
  const actionFailure =
    downloadError?.scope === scope && downloadError.target === target && missing
      ? downloadError.failure
      : preview.error;
  return {
    ...preview,
    downloadVersion,
    file,
    info: info ?? null,
    error: (info ? null : read.failure) ?? actionFailure,
    refreshFailure:
      info && read.failure
        ? { failure: read.failure, retry: read.retry }
        : null,
    availabilityKnown: true,
    availabilityOmitted: false,
    availabilityFailure: undefined,
    pictureSize: null,
    setPictureSize: () => {},
    retry: reload,
    mediaFailed: () => setMediaError({ scope, key: mediaKey }),
    attempt,
    failed: mediaError?.scope === scope && mediaError.key === mediaKey,
    busy:
      preview.busy || (fetching?.scope === scope && fetching.target === target),
    missing,
    awaited: false,
    stored: undefined,
    link:
      selection?.label && workspace
        ? `<ticketd://attachment/${workspace}/${target}>`
        : "",
  };
}
