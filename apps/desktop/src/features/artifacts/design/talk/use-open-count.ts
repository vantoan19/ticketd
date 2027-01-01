/**
 * How much is open on a Design, comments that still wait included: the one number of its
 * Discussion button and of "Open" in the panel.
 */
import { useEffect, useState } from "react";
import { useChatFeature } from "@/features/chats/use-chats";
import { designConversation } from "@/lib/api/design-conversation";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useWaiting } from "../comments/use-waiting";

export function useOpenCount(
  artifactId: string | null,
  /** Changes when a comment is written from here. */
  changed: string,
  /** The open Discussions already read: shown until the conversation answers. */
  known: number,
) {
  const { revision } = useChatFeature();
  const changes = useWorkspaceChange();
  const { waiting } = useWaiting(artifactId);
  const [read, setRead] = useState<{ artifactId: string; open: number }>();
  useEffect(() => {
    if (!artifactId) return;
    let current = true;
    designConversation
      .page({ artifact_id: artifactId, filter: "all", limit: 1 })
      .then(
        (page) => current && setRead({ artifactId, open: page.open }),
        // The button still counts what it knows.
        () => {},
      );
    return () => {
      current = false;
    };
  }, [artifactId, revision, changes, changed]);
  if (!artifactId) return 0;
  // A reply that waits belongs to a comment already counted.
  const added = waiting.filter((each) => !each.reply && !each.gone).length;
  return (read?.artifactId === artifactId ? read.open : known) + added;
}
