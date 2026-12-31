import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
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
      status: ArtifactDesignStatus;
      /** Only a version with a usable list of screens opens a preview. */
      session: HtmlPreviewSession | null;
    };

/**
 * The list of screens and the preview session of exactly one version. The session
 * is kept alive while this is mounted, and replaced if the desktop ended it.
 */
export function useDesignPreview(artifactId: string, versionId: string) {
  const [attempt, setAttempt] = useState(0);
  const key = `${artifactId}/${versionId}/${attempt}`;
  const [loaded, setLoaded] = useState<{ key: string; value: DesignPreview }>();
  const kept = useRef<ReturnType<typeof keepPreviewAlive>>(undefined);
  // A removed File ends its preview, so ask as soon as anything changed.
  useOnWorkspaceChange(() => kept.current?.check());
  useEffect(() => {
    let cancelled = false;
    let token: string | undefined;
    const close = (opened: string) =>
      void artifactDesign.closePreview(opened).catch(() => {});
    const release = () => {
      kept.current?.();
      kept.current = undefined;
      if (token) close(token);
      token = undefined;
    };
    const fail = (error: unknown, sentence?: string) => {
      if (cancelled) return;
      const failure = describeFailure(error, "open this Design");
      setLoaded({
        key,
        value: {
          state: "failed",
          failure: sentence ? { ...failure, sentence } : failure,
        },
      });
    };
    const open = async (status: ArtifactDesignStatus) => {
      const session = await artifactDesign.openPreview(artifactId, versionId);
      if (cancelled) return close(session.token);
      token = session.token;
      kept.current = keepPreviewAlive(session.token, () => {
        release();
        // The old screens stay up until the new session is there.
        open(status).catch((error: unknown) =>
          fail(
            error,
            "It is no longer available here. Its Files may have been removed.",
          ),
        );
      });
      setLoaded({ key, value: { state: "open", status, session } });
    };
    void (async () => {
      try {
        const status = await artifactDesign.status(artifactId, versionId);
        if (cancelled) return;
        if (status.status === "ready" && status.design.screens.length > 0)
          await open(status);
        else
          setLoaded({
            key,
            value: { state: "open", status, session: null },
          });
      } catch (error) {
        fail(error);
      }
    })();
    return () => {
      cancelled = true;
      release();
    };
  }, [artifactId, versionId, key]);
  const preview: DesignPreview =
    loaded?.key === key ? loaded.value : { state: "loading" };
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

/**
 * Whether a frame is within one screen of its scrolling mat. A large Design
 * keeps only those frames loaded.
 */
export function useNearMat(
  mat: HTMLElement | null,
  element: RefObject<HTMLElement | null>,
) {
  const supported = typeof IntersectionObserver !== "undefined";
  const [near, setNear] = useState(!supported);
  useEffect(() => {
    const target = element.current;
    if (!supported || !mat || !target) return;
    const observer = new IntersectionObserver(
      (entries) => {
        const last = entries.at(-1);
        if (last) setNear(last.isIntersecting);
      },
      { root: mat, rootMargin: "100%" },
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [mat, element, supported]);
  return near;
}
