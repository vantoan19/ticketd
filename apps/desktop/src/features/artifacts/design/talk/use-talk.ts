/**
 * The pages of one Design's conversation: the latest one, older ones as they are asked
 * for, and everything shown read again when the Workspace or a Chat moves.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { useChatFeature } from "@/features/chats/use-chats";
import {
  designConversation,
  type DesignTalkPage,
  type TalkFilter,
} from "@/lib/api/design-conversation";
import { describeFailure } from "@/lib/api/describe-failure";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";

type Read = { key: string; page: DesignTalkPage };

export function useTalk(
  artifactId: string,
  filter: TalkFilter,
  /** Changes when a comment is written from here. */
  changed = "",
  sent = 0,
) {
  const key = `${artifactId}/${filter}`;
  const { revision } = useChatFeature();
  const changes = useWorkspaceChange();
  const [read, setRead] = useState<Read>();
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [asked, setAsked] = useState(0);
  const page = read?.key === key ? read.page : undefined;
  // What a read again starts from: the oldest entry on screen.
  const first = useRef<{ key: string; cursor: string }>(undefined);
  const latest = useRef(0);
  const older = useRef(false);

  useEffect(() => {
    const turn = ++latest.current;
    const from = first.current?.key === key ? first.current.cursor : undefined;
    designConversation
      .page({ artifact_id: artifactId, filter, ...(from && { from }) })
      .then(
        (next) => {
          if (latest.current !== turn) return;
          const cursor = next.entries[0]?.cursor;
          first.current = cursor ? { key, cursor } : undefined;
          setFailure(null);
          setRead({ key, page: next });
        },
        (error: unknown) => {
          if (latest.current === turn)
            setFailure(describeFailure(error, "read the Discussion"));
        },
      );
  }, [artifactId, filter, key, revision, changes, changed, asked, sent]);

  const before = page?.before ?? null;
  const loadOlder = useCallback(() => {
    if (!before || older.current) return;
    older.current = true;
    designConversation
      .page({ artifact_id: artifactId, filter, before })
      .then(
        (earlier) =>
          setRead((now) => {
            if (now?.key !== key || now.page.before !== before) return now;
            const cursor = earlier.entries[0]?.cursor;
            if (cursor) first.current = { key, cursor };
            return {
              key,
              page: {
                ...now.page,
                before: earlier.before,
                entries: [...earlier.entries, ...now.page.entries],
              },
            };
          }),
        (error: unknown) =>
          setFailure(describeFailure(error, "read the earlier Discussion")),
      )
      .finally(() => {
        older.current = false;
      });
  }, [artifactId, filter, key, before]);

  return {
    page,
    failure,
    loadOlder,
    reload: useCallback(() => setAsked((n) => n + 1), []),
  };
}
