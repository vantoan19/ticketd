import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { keepPreviewAlive } from "@/features/attachments/html-preview-session";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import {
  artifactDesign,
  type ArtifactDesignStatus,
} from "@/lib/api/artifact-design";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useOnWorkspaceChange } from "@/lib/workspace-change";

export type DesignPreview =
  | { state: "loading" }
  | { state: "failed"; failure: FailureDescription }
  | {
      state: "open";
      /** The version this is the list of. */
      versionId: string;
      status: ArtifactDesignStatus;
      /**
       * Only a version with a usable list of screens opens a preview, a moment
       * later; with `onePage`, one without a list does too, if it can.
       */
      session: HtmlPreviewSession | null;
    };

const failedToOpen = (error: unknown, sentence?: string): DesignPreview => {
  const failure = describeFailure(error, "open this Design");
  return {
    state: "failed",
    failure: sentence ? { ...failure, sentence } : failure,
  };
};

/**
 * The list of screens and the preview session of one version. While another
 * version of the same Design is read, the one before stays up. A session is opened
 * only for the version the person has come to rest at (`rested`), is kept alive
 * while this is mounted, and is replaced if the desktop ended it.
 */
export function useDesignPreview(
  artifactId: string,
  /** None while there is no version to read. */
  versionId: string | null,
  rested = versionId,
  /** The version may be a single page without a list. */
  onePage = false,
) {
  const [attempt, setAttempt] = useState(0);
  const key = `${artifactId}/${versionId}/${attempt}`;
  const [loaded, setLoaded] = useState<{
    artifactId: string;
    versionId: string;
    key: string;
    value: DesignPreview;
  }>();
  const [opened, setOpened] = useState<{
    key: string;
    session: HtmlPreviewSession;
  }>();
  /** The single page that could not be opened as a screen. */
  const [refused, setRefused] = useState<string>();
  const kept = useRef<ReturnType<typeof keepPreviewAlive>>(undefined);
  // A removed File ends its preview, so ask as soon as anything changed.
  useOnWorkspaceChange(() => kept.current?.check());

  useEffect(() => {
    if (!versionId) return;
    let cancelled = false;
    const read = (value: DesignPreview) => {
      // A list that arrives late never replaces a newer choice.
      if (!cancelled) setLoaded({ artifactId, versionId, key, value });
    };
    void artifactDesign.status(artifactId, versionId).then(
      // Frames and names are drawn from the list, before the preview is open.
      (status) => read({ state: "open", versionId, status, session: null }),
      (error: unknown) => read(failedToOpen(error)),
    );
    return () => {
      cancelled = true;
    };
  }, [artifactId, versionId, key]);

  // Set once the version's screens are up and it is the one come to rest at.
  const found =
    loaded?.key === key && loaded.value.state === "open"
      ? loaded.value.status
      : null;
  const alone = onePage && found?.status === "none";
  const toOpen =
    rested === versionId &&
    (alone || (found?.status === "ready" && found.design.screens.length > 0))
      ? key
      : null;
  useEffect(() => {
    if (!toOpen || !versionId) return;
    let cancelled = false;
    let token: string | undefined;
    const close = (id: string) =>
      void artifactDesign.closePreview(id).catch(() => {});
    const release = () => {
      kept.current?.();
      kept.current = undefined;
      if (token) close(token);
      token = undefined;
    };
    const fail = (error: unknown, sentence?: string) => {
      if (cancelled) return;
      setLoaded({
        artifactId,
        versionId,
        key: toOpen,
        value: failedToOpen(error, sentence),
      });
    };
    const open = async () => {
      const session = await artifactDesign.openPreview(artifactId, versionId);
      if (cancelled) return close(session.token);
      token = session.token;
      kept.current = keepPreviewAlive(session.token, () => {
        release();
        // The old screens stay up until the new session is there.
        open().catch((error: unknown) =>
          fail(
            error,
            "It is no longer available here. Its Files may have been removed.",
          ),
        );
      });
      setOpened({ key: toOpen, session });
    };
    open().catch((error: unknown) => {
      // Without a preview a single page stays the ordinary one.
      if (alone && !cancelled) setRefused(toOpen);
      else fail(error);
    });
    return () => {
      cancelled = true;
      release();
      setOpened(undefined);
    };
  }, [artifactId, versionId, toOpen, alone]);

  /** The single page shown last, which stands while the next one is read. */
  const [held, setHeld] = useState<{
    artifactId: string;
    preview: Extract<DesignPreview, { state: "open" }>;
  }>();
  let preview: DesignPreview = { state: "loading" };
  if (loaded?.artifactId === artifactId) {
    const { value } = loaded;
    // A failure of another version or try says nothing about this one.
    if (value.state === "open") {
      const session = opened?.key === key ? opened.session : null;
      // A single page is shown as one screen or not at all, so it waits.
      const waits =
        onePage &&
        value.status.status === "none" &&
        !session &&
        refused !== loaded.key;
      if (!waits) preview = { ...value, session };
      else if (held?.artifactId === artifactId) preview = held.preview;
      if (
        onePage &&
        value.status.status === "none" &&
        session &&
        held?.preview.session !== session
      )
        setHeld({ artifactId, preview: { ...value, session } });
    } else if (loaded.key === key) preview = value;
  }
  return { preview, retry: () => setAttempt((count) => count + 1) };
}

/** The measured size of an element, zero until the first measure. */
export function useElementSize(element: HTMLElement | null) {
  const [size, setSize] = useState({ width: 0, height: 0 });
  useLayoutEffect(() => {
    if (!element) return;
    const measure = () =>
      setSize((current) =>
        current.width === element.clientWidth &&
        current.height === element.clientHeight
          ? current
          : { width: element.clientWidth, height: element.clientHeight },
      );
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [element]);
  return size;
}
