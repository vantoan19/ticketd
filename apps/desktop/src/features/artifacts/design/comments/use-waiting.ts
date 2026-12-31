/** The comments that wait on a Design, the same in every window. */
import { useCallback, useEffect, useState } from "react";
import { useChatFeature } from "@/features/chats/use-chats";
import { designWaiting, type DesignWaiting } from "@/lib/api/design-waiting";
import { useWorkspaceChange } from "@/lib/workspace-change";

const NONE: DesignWaiting[] = [];

export function useWaiting(artifactId: string | null) {
  // A Chat decides whether a comment is on its way.
  const { revision } = useChatFeature();
  const changes = useWorkspaceChange();
  const [asked, setAsked] = useState(0);
  const reload = useCallback(() => setAsked((n) => n + 1), []);
  const [read, setRead] = useState<{
    artifactId: string;
    waiting: DesignWaiting[];
  } | null>(null);
  useEffect(() => {
    if (!artifactId) return;
    let current = true;
    designWaiting.list(artifactId).then(
      (waiting) => current && setRead({ artifactId, waiting }),
      // The Design reads without them.
      () => {},
    );
    return () => {
      current = false;
    };
  }, [artifactId, revision, changes, asked]);
  useEffect(() => {
    if (!artifactId) return;
    const listening = designWaiting.changed(
      (changed) => changed === artifactId && reload(),
    );
    return () => {
      // The stop can itself fail; nothing is left to do then.
      void listening.then((stop) => stop()).catch(() => {});
    };
  }, [artifactId, reload]);
  return {
    waiting: read?.artifactId === artifactId ? read.waiting : NONE,
    reload,
  };
}
