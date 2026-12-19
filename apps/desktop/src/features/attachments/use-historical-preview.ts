import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  attachments,
  type AttachmentRevision,
  type PreviewInfo,
} from "@/lib/api/attachments";
import { describeFailure } from "@/lib/api/describe-failure";
import { syncApi } from "@/lib/sync-api";
import { useWorkspaceScope } from "@/lib/workspace-change";
import { useVisible } from "@/lib/workspace-reads/visibility-context";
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
  const [retry, setRetry] = useState(0);
  const [mediaError, setMediaError] = useState<{
    scope: symbol;
    key: string;
  }>();
  const autoFetched = useRef(new Set<string>());
  const [fetching, setFetching] = useState<{ scope: symbol; target: string }>();
  const [loaded, setLoaded] = useState<{
    scope: symbol;
    target: string;
    retry: number;
    info?: PreviewInfo;
    failure?: ReturnType<typeof describeFailure>;
  }>();
  const revision = selection?.id;
  const pinned = revision !== undefined && revision === preview.pinned?.id;
  const target = id && revision ? `${id}~${revision}` : undefined;
  const selected =
    loaded?.scope === scope &&
    loaded.target === target &&
    loaded.retry === retry
      ? loaded
      : undefined;
  useLayoutEffect(() => {
    autoFetched.current.clear();
  }, [scope]);
  useEffect(() => {
    if (!visible || !workspace || !id || !revision || !target) return;
    let ignore = false;
    void (async () => {
      const info = await attachments.preview(workspace, target);
      if (ignore) return;
      setLoaded({ scope, target, retry, info });
      if (
        !pinned ||
        (info.status !== "missing" && info.status !== "incomplete") ||
        autoFetched.current.has(target)
      )
        return;
      setFetching({ scope, target });
      try {
        const settings = await syncApi.settings();
        if (ignore) return;
        autoFetched.current.add(target);
        if (settings.attachment_download !== "on_open") return;
        await attachments.downloadRevision(id, revision);
        const downloaded = await attachments.preview(workspace, target);
        if (!ignore) setLoaded({ scope, target, retry, info: downloaded });
      } catch (error: unknown) {
        if (!ignore)
          setLoaded({
            scope,
            target,
            retry,
            info,
            failure: describeFailure(error, "download this version"),
          });
      } finally {
        if (!ignore) setFetching(undefined);
      }
    })().catch((error: unknown) => {
      if (!ignore)
        setLoaded({
          scope,
          target,
          retry,
          failure: describeFailure(error, "read this version"),
        });
    });
    return () => {
      ignore = true;
      setFetching((current) =>
        current?.scope === scope && current.target === target
          ? undefined
          : current,
      );
    };
  }, [workspace, id, revision, target, retry, pinned, scope, visible]);
  const info = selected?.info;
  const snapshot = info?.attachment ?? preview.file;
  const filename = selection?.filename;
  const file = useMemo(
    () =>
      snapshot && target && filename
        ? { ...snapshot, id: target, original_filename: filename }
        : null,
    [snapshot, target, filename],
  );
  const reload = () => setRetry((count) => count + 1);
  const downloadVersion =
    id && revision
      ? () =>
          preview.action("download this version", async () => {
            await attachments.downloadRevision(id, revision);
            reload();
          })
      : undefined;
  if (!file) return { ...preview, downloadVersion };
  const mediaKey = `${target}/${retry}`;
  return {
    ...preview,
    downloadVersion,
    file,
    info: info ?? null,
    error: selected?.failure ?? preview.error,
    availabilityKnown: true,
    availabilityOmitted: false,
    availabilityFailure: undefined,
    pictureSize: null,
    setPictureSize: () => {},
    retry: reload,
    mediaFailed: () => setMediaError({ scope, key: mediaKey }),
    attempt: retry,
    failed:
      Boolean(selected?.failure) ||
      (mediaError?.scope === scope && mediaError.key === mediaKey),
    busy:
      preview.busy || (fetching?.scope === scope && fetching.target === target),
    missing: info?.status === "missing" || info?.status === "incomplete",
    awaited: false,
    stored: undefined,
    link:
      selection?.label && workspace
        ? `<ticketd://attachment/${workspace}/${target}>`
        : "",
  };
}
