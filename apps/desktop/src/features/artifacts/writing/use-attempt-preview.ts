import {
  useCallback,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
} from "react";
import { keepPreviewAlive } from "@/features/attachments/html-preview-session";
import { useOnWorkspaceChange } from "@/lib/workspace-change";
import { artifactAttempts } from "@/lib/api/artifact-attempts";
import type { HtmlPreviewSession } from "@/lib/api/attachments";

/** The exact contents of each delivered screen, by screen. */
export type DeliveredScreens = ReadonlyMap<string, string>;

const NO_SCREENS: DeliveredScreens = new Map();

/** Long enough for frames that are still loading from a replaced session. */
const CLOSE_AFTER_MS = 5_000;

const close = (token: string) =>
  void artifactAttempts.closePreview(token).catch(() => {});

/**
 * A preview of the screens that arrived. A session reads only the Files that were
 * there when it opened, so a new one opens whenever they change, and `screens` is
 * what the returned session can draw. The last one stays until the next is ready;
 * frames already loaded keep what they show.
 */
export function useAttemptPreview(
  id: string,
  delivered: DeliveredScreens,
  openPreview: (
    id: string,
  ) => Promise<HtmlPreviewSession> = artifactAttempts.openPreview,
) {
  const [opened, setOpened] = useState<{
    id: string;
    session: HtmlPreviewSession;
    screens: DeliveredScreens;
  }>();
  const [retry, setRetry] = useState(0);
  const [failure, setFailure] = useState<{ reason: unknown }>();
  const open = useRef<string | undefined>(undefined);
  const contents = [...delivered].flat().join("\n");
  const ready = useEffectEvent(
    (session: HtmlPreviewSession, screens: DeliveredScreens) => {
      const replaced = open.current;
      if (replaced) setTimeout(() => close(replaced), CLOSE_AFTER_MS);
      open.current = session.token;
      setFailure(undefined);
      setOpened({ id, session, screens });
    },
  );
  const wanted = useEffectEvent(() => delivered);
  useEffect(() => {
    if (!contents) return;
    let cancelled = false;
    const screens = wanted();
    openPreview(id).then(
      (session) => (cancelled ? close(session.token) : ready(session, screens)),
      (reason) => !cancelled && setFailure({ reason }),
    );
    return () => {
      cancelled = true;
    };
  }, [id, contents, retry, openPreview]);
  const current = opened?.id === id ? opened : undefined;
  const token = current?.session.token;
  const check = useRef<(() => void) | undefined>(undefined);
  useOnWorkspaceChange(() => check.current?.(), !!token);
  useEffect(() => {
    if (!token) return;
    const keep = keepPreviewAlive(token, () => {
      setOpened((preview) =>
        preview?.session.token === token ? undefined : preview,
      );
      setRetry((n) => n + 1);
    });
    check.current = keep.check;
    return () => {
      check.current = undefined;
      keep();
    };
  }, [token]);
  useEffect(
    () => () => {
      if (open.current) close(open.current);
      open.current = undefined;
    },
    [id],
  );
  const screens = current?.screens ?? NO_SCREENS;
  const keyOf = useCallback(
    (screen: string) => JSON.stringify([token, screens.get(screen)]),
    [token, screens],
  );
  return {
    session: current?.session ?? null,
    screens,
    keyOf,
    failure,
    retry: () => setRetry((count) => count + 1),
  };
}
