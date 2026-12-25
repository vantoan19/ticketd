import { useEffect, useRef, useState } from "react";
import { artifactAttempts } from "@/lib/api/artifact-attempts";
import type { HtmlPreviewSession } from "@/lib/api/attachments";

/**
 * A preview of the screens that arrived. A session reads only the Files that were
 * there when it opened, so a new one opens whenever they change. The last one
 * stays until the next is ready; frames already loaded keep what they show.
 */
export function useAttemptPreview(id: string, delivered: string) {
  const [session, setSession] = useState<{
    id: string;
    value: HtmlPreviewSession;
  }>();
  const [retry, setRetry] = useState(0);
  const [failed, setFailed] = useState(false);
  const open = useRef<string | undefined>(undefined);
  const close = (token: string) =>
    void artifactAttempts.closePreview(token).catch(() => {});
  useEffect(() => {
    if (!delivered) return;
    let cancelled = false;
    artifactAttempts.openPreview(id).then(
      (value) => {
        if (cancelled) return close(value.token);
        if (open.current) close(open.current);
        open.current = value.token;
        setFailed(false);
        setSession({ id, value });
      },
      () => !cancelled && setFailed(true),
    );
    return () => {
      cancelled = true;
    };
  }, [id, delivered, retry]);
  useEffect(
    () => () => {
      if (open.current) close(open.current);
      open.current = undefined;
    },
    [id],
  );
  return {
    session: session?.id === id ? session.value : null,
    failed,
    retry: () => setRetry((count) => count + 1),
  };
}
