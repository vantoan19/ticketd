import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useAvailability } from "@/features/sync-review/availability";
import { useSyncStatus } from "@/features/sync/sync-status";
import {
  attachments,
  type Attachment,
  type DriveCopyInspection,
  type PreviewInfo,
} from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceScope } from "@/lib/workspace-change";
import { skip, useRead, useVisible } from "@/lib/workspace-reads";
import {
  attachmentLinkRead,
  attachmentWorkspaceRead,
} from "@/lib/workspace-reads/attachment-reads";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import { syncApi } from "@/lib/sync-api";
import { shownPicture } from "./card-preview";
import { purged } from "./file-words";
import type { Size } from "./image-layout";

export type PreviewTarget =
  { uri: string } | { id: string; initial?: Attachment | undefined };

const missingLink = describeFailure(
  new BridgeFailure(
    "not_found",
    "This Workspace did not list the linked file.",
  ),
  "find the linked file",
);

type PreviewError = {
  source: "read" | "action";
  failure: FailureDescription;
};

/**
 * Everything the preview knows and does about one file, shared by the viewer
 * dialog and the library's detail pane. Viewing never edits content.
 */
export function usePreview(
  target: PreviewTarget,
  warm?: Map<string, PreviewInfo>,
  active = true,
  options?: { currentRequired?: boolean },
) {
  const currentRequired = options?.currentRequired ?? true;
  const scope = useWorkspaceScope();
  const visible = useVisible() && active;
  const id = "id" in target ? target.id : undefined;
  const uri = "uri" in target ? target.uri : undefined;
  const initial = "initial" in target ? (target.initial ?? null) : null;
  // Known from an earlier open, so the first answer needed is the file's own.
  const owner = useRead(attachmentWorkspaceRead, null, { active });
  const workspace = owner.value ?? "";
  const link = useRead(attachmentLinkRead, uri ?? skip, { active });
  const linkedFile = link.value;
  const pinned = linkedFile?.kept_version;
  const neighbor = id ? warm?.get(id) : undefined;
  const prefetched =
    neighbor && (!initial || neighbor.attachment.locator === initial.locator)
      ? neighbor
      : null;
  const initialFile = initial ?? linkedFile ?? prefetched?.attachment ?? null;
  const [file, setFile] = useState<Attachment | null>(initialFile);
  const [lastLinkedFile, setLastLinkedFile] = useState(linkedFile);
  const [info, setInfo] = useState<PreviewInfo | null>(prefetched);
  // The size of a loaded picture whose header did not say it. It holds for one stored copy.
  const [measured, setMeasured] = useState<{ locator: string; size: Size }>();
  const [bundle, setBundle] = useState<{
    scope: symbol;
    locator: string;
    pages: number;
  }>();
  const recordBundle = useCallback(
    (locator: string, pages: number) => {
      setBundle({ scope, locator, pages });
    },
    [scope],
  );
  const [copy, setCopy] = useState<DriveCopyInspection | null>(null);
  const [attempt, setAttempt] = useState(0);
  const refreshDrive = useCallback(() => setAttempt((value) => value + 1), []);
  const [failed, setFailed] = useState(false);
  const [inspectError, setInspectError] = useState<FailureDescription | null>(
    null,
  );
  const [previewError, setError] = useState<PreviewError | null>(null);
  const [busy, setBusy] = useState(false);
  const generation = useRef(0);
  // The viewer steps through files without remounting: a new target starts from
  // nothing of the last one's state. A neighbor read ahead shows at once and is
  // still read again, so the state shown is never older than this open.
  const identity = `${id ?? ""}|${uri ?? ""}`;
  const [lastLocator, setLastLocator] = useState(initial?.locator);
  const [shown, setShown] = useState({ identity, scope });
  // Counts the viewer's visits: stepping away and back to a file is a new visit, so an
  // action started on the first cannot settle the second's state.
  const [visit, setVisit] = useState(0);
  const [currentVisit, setCurrentVisit] = useState<number>();
  // What the viewer shows now, for work that finishes later: it must not touch
  // the state of a file that was stepped to in the meantime.
  const latest = useRef({
    visit,
    fileId: undefined as string | undefined,
  });
  const locatorChanged = lastLocator !== initial?.locator;
  if (locatorChanged) setLastLocator(initial?.locator);
  const replacedPayload =
    locatorChanged &&
    initial &&
    file?.id === initial.id &&
    file.locator !== initial.locator;
  if (shown.identity !== identity || shown.scope !== scope || replacedPayload) {
    if (replacedPayload) setAttempt((value) => value + 1);
    const replaced = shown.scope !== scope;
    setShown({ identity, scope });
    setVisit((value) => value + 1);
    setFile(replaced ? null : initialFile);
    setLastLinkedFile(linkedFile);
    setInfo(replaced ? null : prefetched);
    setCopy(null);
    setFailed(false);
    setInspectError(null);
    setError(null);
    setBusy(false);
  } else if (lastLinkedFile !== linkedFile) {
    setLastLinkedFile(linkedFile);
    if (linkedFile !== undefined) {
      setFile(linkedFile);
      if (linkedFile?.locator !== lastLinkedFile?.locator) {
        setInfo(null);
        setFailed(false);
      }
    }
  }
  const resolvedId =
    pinned && !currentRequired ? undefined : (id ?? linkedFile?.id);
  const [confirmedStorageTarget, setConfirmedStorageTarget] =
    useState<string>();
  const availability = useAvailability(
    resolvedId && file?.kind !== "external_reference" ? [resolvedId] : [],
    active,
  );
  useLayoutEffect(() => {
    latest.current = { visit, fileId: file?.id };
  });
  const stored = resolvedId ? availability.of(resolvedId) : undefined;
  const availabilityKnown = !resolvedId || availability.knownFor(resolvedId);
  const availabilityOmitted = Boolean(
    resolvedId && availability.omittedFor(resolvedId),
  );
  const storageTarget =
    visible && resolvedId && availability.hereFor(resolvedId)
      ? `${visit}/${resolvedId}/${linkedFile?.locator ?? ""}`
      : undefined;
  const storageCurrent = Boolean(
    resolvedId && availability.currentFor(resolvedId) && (!uri || link.current),
  );
  // A new visit waits for any missed storage change. Once confirmed, later
  // background refreshes can keep the running viewer while the answer arrives.
  if (storageTarget !== confirmedStorageTarget) {
    const confirmed = storageCurrent ? storageTarget : undefined;
    if (confirmed !== confirmedStorageTarget)
      setConfirmedStorageTarget(confirmed);
  }
  const canReadBytes = Boolean(
    storageTarget &&
    (storageCurrent || confirmedStorageTarget === storageTarget),
  );
  const availabilityFailure = resolvedId
    ? availability.failureFor(resolvedId)
    : undefined;
  // The bytes are still in the sync storage, or on their way: there is nothing to preview
  // yet. Once they arrive the preview is read again.
  const awaited = stored !== undefined && stored.state !== "downloaded";
  const missingRecord =
    availabilityOmitted && inspectError?.code === "not_found";
  const error = missingRecord
    ? inspectError
    : ((awaited && previewError?.source === "read"
        ? null
        : previewError?.failure) ??
      (linkedFile ? null : link.failure) ??
      (linkedFile === null ? missingLink : null) ??
      (workspace ? null : owner.failure) ??
      (file && !availabilityOmitted ? null : inspectError));
  const absent =
    visible &&
    workspace &&
    file &&
    !availabilityFailure &&
    (!uri || link.current) &&
    (!pinned || currentVisit === visit) &&
    stored?.state === "not_downloaded"
      ? stored.id
      : "";
  const sync = useSyncStatus();
  // The storage wants the person back before it hands the file over.
  const signedOut =
    absent !== "" &&
    (sync.status?.recovery === "authorization_expired" ||
      error?.code === "not_signed_in" ||
      error?.code === "unauthenticated");
  const { download } = availability;
  const manualDownloads = useRef(new Map<string, number>());
  // Where Attachments download when opened, opening one is what fetches it:
  // once per file, so a download that failed waits for the Download button, even
  // after the viewer stepped away and came back.
  const fetched = useRef(new Set<string>());
  useLayoutEffect(() => {
    fetched.current.clear();
    manualDownloads.current.clear();
  }, [scope]);
  useEffect(() => {
    if (!absent || fetched.current.has(absent)) return;
    fetched.current.add(absent);
    const revision = manualDownloads.current.get(absent);
    const superseded = () => manualDownloads.current.get(absent) !== revision;
    void syncApi
      .settings()
      .then((settings) =>
        settings.attachment_download === "on_open" && !superseded()
          ? download(absent)
          : undefined,
      )
      .catch((reason: unknown) => {
        if (
          latest.current.visit === visit &&
          latest.current.fileId === absent &&
          !superseded()
        )
          setError({
            source: "action",
            failure: describeFailure(reason, "download"),
          });
      });
  }, [absent, download, visit]);
  const linkedLocator = linkedFile?.locator;

  // An ID-only caller may need metadata to describe a remote file. This
  // record lookup does not open the payload.
  const needsMetadata = (awaited && !file) || availabilityOmitted;
  const retryAvailability = availability.retryFor;
  useEffect(() => {
    if (!visible || !workspace || !id || !needsMetadata) return;
    let active = true;
    void attachments.inspect(id).then(
      (attachment) => {
        if (!active) return;
        setFile(attachment);
        setInspectError(null);
        if (availabilityOmitted) void retryAvailability(id);
      },
      (reason: unknown) => {
        if (!active) return;
        const failure = describeFailure(reason, "load the file");
        if (availabilityOmitted && failure.code === "not_found") setInfo(null);
        setInspectError(failure);
      },
    );
    return () => {
      active = false;
    };
  }, [
    workspace,
    id,
    needsMetadata,
    availabilityOmitted,
    retryAvailability,
    attempt,
    scope,
    visible,
  ]);

  useEffect(() => {
    const current = ++generation.current;
    if (!visible || !workspace || !resolvedId || !canReadBytes) return;
    let read = false;
    void (async () => {
      const preview = await attachments.preview(workspace, resolvedId);
      if (generation.current !== current) return;
      setFile(preview.attachment);
      setInfo(preview);
      // A picture drawn before this answer may have failed for what it now explains.
      setFailed(false);
      setError((previous) => (previous?.source === "action" ? previous : null));
      read = true;
      setCopy(null);
      if (preview.attachment.kind === "external_reference") {
        const inspection = await attachments.inspectDriveCopy(resolvedId);
        if (generation.current === current) setCopy(inspection);
      }
    })().catch((reason: unknown) => {
      if (generation.current !== current) return;
      // A neighbor read ahead is not kept over a read of the file itself that failed.
      if (!read) setInfo(null);
      setError({
        source: "read",
        failure: describeFailure(reason, "load the preview"),
      });
    });
    return () => {
      generation.current += 1;
    };
  }, [
    identity,
    workspace,
    resolvedId,
    linkedLocator,
    attempt,
    canReadBytes,
    scope,
    visible,
  ]);
  async function action(verb: string, run: () => Promise<void>) {
    // The same file's metadata may reload while this runs (its download finished);
    // only a new visit (stepping to a file, even back to this one) hands the viewer's
    // state over.
    const target = latest.current.visit;
    setBusy(true);
    setError(null);
    try {
      await run();
    } catch (reason) {
      if (latest.current.visit === target)
        setError({ source: "action", failure: describeFailure(reason, verb) });
    } finally {
      if (latest.current.visit === target) setBusy(false);
    }
  }
  function downloadManually(verb = "download") {
    if (!file) return;
    const revisions = manualDownloads.current;
    revisions.set(file.id, (revisions.get(file.id) ?? 0) + 1);
    void action(verb, () => download(file.id));
  }
  function mediaFailed() {
    setFailed(true);
    if (!file || !workspace || !canReadBytes || !info) return;
    const current = generation.current;
    // A decode error alone cannot distinguish unsupported codecs from lost bytes.
    void attachments
      .preview(workspace, file.id)
      .then((next) => {
        if (generation.current === current) {
          setInfo(next);
          setFile(next.attachment);
        }
      })
      .catch(() => {});
  }
  /** Reads the file again: after a transient failure, or a change elsewhere. */
  function retry() {
    if (uri) void link.retry();
    if (owner.failure) void owner.retry();
    setInfo(null);
    setFailed(false);
    setInspectError(null);
    setError(null);
    setAttempt((value) => value + 1);
  }
  /** Reads the file again, but only while it is still the one shown. */
  function retryIfShown(fileId: string) {
    if (latest.current.fileId === fileId) retry();
  }
  function renamed(next: Attachment) {
    if (latest.current.visit !== visit || latest.current.fileId !== next.id)
      return;
    setFile(next);
    setInfo((previous) =>
      previous ? { ...previous, attachment: next } : null,
    );
  }
  // A picture its thumbnail showed is drawn while the file is read.
  const known =
    workspace && !info && !error && !failed && initial
      ? shownPicture(initial.id, initial.locator)
      : undefined;
  const external = file?.kind === "external_reference";
  const uploadedCopy =
    file?.uploaded_copy === true ||
    info?.uploaded_copy === true ||
    copy !== null;
  return {
    file,
    pinned,
    // The file is addressed by its Workspace: facts known sooner wait for that id.
    info: workspace ? info : null,
    known,
    pictureSize: failed
      ? null
      : ((measured && measured.locator === file?.locator
          ? measured.size
          : info?.picture) ?? null),
    setPictureSize: (size: Size) => {
      if (file) setMeasured({ locator: file.locator, size });
    },
    recordBundle,
    bundlePages: (locator: string) =>
      bundle?.scope === scope && bundle.locator === locator
        ? bundle.pages
        : undefined,
    copy,
    workspace,
    attempt,
    refreshDrive,
    failed: failed && info !== null,
    mediaFailed,
    retry,
    retryIfShown,
    renamed,
    error,
    refreshFailure:
      linkedFile && link.failure
        ? { failure: link.failure, retry: link.retry }
        : null,
    busy,
    action,
    downloadManually,
    viewCurrent: () => setCurrentVisit(visit),
    availability,
    availabilityKnown,
    availabilityOmitted,
    availabilityFailure,
    stored,
    awaited,
    signedOut,
    external,
    uploadedCopy,
    gone: file ? purged(file) : false,
    // A file still in the sync storage reads as missing here; it is waiting, not lost.
    missing:
      !awaited &&
      availabilityKnown &&
      (info?.status === "missing" || info?.status === "incomplete"),
    link:
      workspace && file ? `<ticketd://attachment/${workspace}/${file.id}>` : "",
  };
}

export type Preview = ReturnType<typeof usePreview>;

/** Reads the neighbors' previews ahead of a step, so the next file shows at once. */
export function useReadAhead(
  workspace: string,
  ids: string[],
  ready: boolean,
  warm: Map<string, PreviewInfo>,
) {
  const requested = ready ? ids : [];
  const availability = useAvailability(requested);
  const eligible = requested
    .filter(
      (id) => id && availability.hereFor(id) && availability.currentFor(id),
    )
    .join("\n");
  const scope = useWorkspaceScope();
  const visible = useVisible();
  useLayoutEffect(() => {
    return () => warm.clear();
  }, [scope, warm]);
  useEffect(() => {
    if (!visible || !workspace || !eligible) return;
    let active = true;
    void (async () => {
      for (const id of eligible.split("\n")) {
        if (!active || warm.has(id)) continue;
        // One neighbor that will not read does not stop the others.
        try {
          const info = await attachments.preview(workspace, id);
          if (active) warm.set(id, info);
        } catch {
          // A step to it reads it again and shows why.
        }
      }
    })();
    return () => {
      active = false;
    };
  }, [workspace, eligible, scope, visible, warm]);
}
