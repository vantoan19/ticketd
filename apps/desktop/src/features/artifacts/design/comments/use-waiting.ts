/** The comments that wait on a Design and what each comment is numbered, the same in every window. */
import { useCallback, useEffect, useState } from "react";
import { useChatFeature } from "@/features/chats/use-chats";
import { designWaiting, type DesignWaiting } from "@/lib/api/design-waiting";
import { useWorkspaceChange } from "@/lib/workspace-change";

const NONE: DesignWaiting[] = [];
const UNNUMBERED: ReadonlyMap<string, number> = new Map();

export function useWaiting(artifactId: string | null) {
  // A Chat decides whether a comment is on its way.
  const { revision } = useChatFeature();
  const changes = useWorkspaceChange();
  const [asked, setAsked] = useState(0);
  const reload = useCallback(() => setAsked((n) => n + 1), []);
  const [read, setRead] = useState<{
    artifactId: string;
    waiting: DesignWaiting[];
    numbers: ReadonlyMap<string, number>;
  } | null>(null);
  useEffect(() => {
    if (!artifactId) return;
    let current = true;
    // Read together, so that no comment is ever drawn without its number.
    Promise.all([
      designWaiting.list(artifactId),
      designWaiting.numbers(artifactId).then(
        (found) => new Map(Object.entries(found)),
        () => UNNUMBERED,
      ),
    ]).then(
      ([waiting, numbers]) =>
        current && setRead({ artifactId, waiting, numbers }),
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
      // Stopping is a call too, and may fail like any.
      void listening.then((stop) => stop()).catch(() => {});
    };
  }, [artifactId, reload]);
  const here = read?.artifactId === artifactId ? read : null;
  return {
    waiting: here?.waiting ?? NONE,
    numbers: here?.numbers ?? UNNUMBERED,
    reload,
  };
}
