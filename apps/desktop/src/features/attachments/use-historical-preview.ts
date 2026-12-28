import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { attachments, type AttachmentRevision } from "@/lib/api/attachments";
import { describeFailure } from "@/lib/api/describe-failure";
import { syncApi } from "@/lib/sync-api";
import { useWorkspaceScope } from "@/lib/workspace-change";
import { skip, useRead, useVisible, useWrote } from "@/lib/workspace-reads";
import { attachmentVersionPreviewRead } from "./file-reads";
import { purged } from "./file-words";
import type { Preview } from "./use-attachment-preview";

export function useHistoricalPreview(
  preview: Preview,
  selection:
    | (Pick<AttachmentRevision, "id" | "filename"> & {
        label?: AttachmentRevision["label"];
      })
    | undefined,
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
  const [fetching, setFetching] = useState<
    readonly { scope: symbol; target: string }[]
  >([]);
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
  const facts = read.value;
  const current = visible && read.current;
  const [visit, setVisit] = useState<{
    scope: symbol;
    target: string | undefined;
    locator?: string;
  }>({
    scope,
    target,
  });
  const sameVisit = visit.scope === scope && visit.target === target;
  if (
    !sameVisit ||
    (current && facts && visit.locator !== facts.attachment.locator)
  ) {
    const locator = current ? facts?.attachment.locator : undefined;
    setVisit({ scope, target, ...(locator !== undefined && { locator }) });
  }
  // A stale answer can keep an already authorized stage on screen. Opening a
  // stage for the first time requires current facts for this version.
  const info =
    current || (sameVisit && visit.locator === facts?.attachment.locator)
      ? facts
      : undefined;
  const missing = info?.status === "missing" || info?.status === "incomplete";
  const canDownload = current && missing && pinned;
  const selectionRef = useRef<{ scope: symbol; target: string | undefined }>(
    null,
  );

  useLayoutEffect(() => {
    autoFetched.current.clear();
  }, [scope]);
  useLayoutEffect(() => {
    selectionRef.current = { scope, target };
    return () => {
      selectionRef.current = null;
    };
  }, [scope, target]);
  useEffect(() => {
    if (
      !canDownload ||
      !id ||
      !revision ||
      !target ||
      autoFetched.current.has(target)
    )
      return;
    const request = { scope, target };
    let eligible = true;
    let started = false;
    const sameWorkspace = () => selectionRef.current?.scope === scope;
    const finish = () => {
      setFetching((pending) => pending.filter((entry) => entry !== request));
    };
    setFetching((pending) => [...pending, request]);
    void (async () => {
      const settings = await syncApi.settings();
      if (!eligible) return;
      autoFetched.current.add(target);
      if (settings.attachment_download !== "on_open") return;
      started = true;
      await attachments.downloadRevision(id, revision);
      if (sameWorkspace()) await wrote();
    })()
      .catch((reason: unknown) => {
        if (
          (eligible || started) &&
          sameWorkspace() &&
          selectionRef.current?.target === target
        )
          setDownloadError({
            ...request,
            failure: describeFailure(reason, "download this version"),
          });
      })
      .finally(() => {
        if (selectionRef.current) finish();
      });
    return () => {
      eligible = false;
      // Rechecking facts can cancel permission to start while settings load.
      // An admitted download owns its pending state until it settles.
      if (!started) finish();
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
    known: undefined,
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
      preview.busy ||
      fetching.some(
        (request) => request.scope === scope && request.target === target,
      ),
    missing,
    gone: purged(file),
    awaited: false,
    stored: undefined,
    link:
      selection?.label && workspace
        ? `<ticketd://attachment/${workspace}/${target}>`
        : "",
  };
}
