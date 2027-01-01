/**
 * Where a comment stands with the latest request that carries it. Only what the
 * Workspace recorded says so; no reply is read for it.
 */
import { useEffect, useState } from "react";
import { useChatFeature } from "@/features/chats/use-chats";
import { designRequests, type DesignRequests } from "@/lib/api/design-requests";
import { useWorkspaceChange } from "@/lib/workspace-change";

export type CommentState = {
  /** What to say about it, if anything. */
  words: string | null;
  /** Somebody works on it, so it is not sent again. */
  busy: boolean;
  /** Its request was answered, so nothing waits for it. */
  answered: boolean;
  /** The reply that answers it, once there is one. */
  replyEntryId: string | null;
  /** The reply is the Agent's general answer, not one for this comment. */
  general: boolean;
};

type Request = DesignRequests["requests"][number];

function words(request: Request, general: boolean): string | null {
  if (request.waiting_version !== null)
    return `A newer version came first. v${request.waiting_version} is kept as unfinished work: choose Save again on it.`;
  switch (request.state) {
    case "waiting":
      return request.paused ? "Waiting in a paused queue" : "On its way";
    case "working":
      return "In work";
    case "unconfirmed":
      return "Delivery not confirmed";
    case "stopped":
      return "Stopped";
    case "unanswered":
      return "No answer. Open the Chat";
    case "answered": {
      if (general) return "No reply of its own";
      const number = request.result?.number;
      if (number) return `Answered in v${number}`;
      return request.result ? "Answered. No new version" : "Answered";
    }
  }
}

/** The state of each comment a request carries, by discussion. */
export function commentStates(
  requests: Request[],
): ReadonlyMap<string, CommentState> {
  const states = new Map<string, CommentState>();
  // Oldest first, so the latest request of a comment is what stays.
  for (const request of requests)
    for (const comment of request.comments)
      states.set(comment.discussion_id, {
        words: words(request, comment.general),
        busy:
          request.waiting_version !== null ||
          request.state === "waiting" ||
          request.state === "working" ||
          request.state === "unconfirmed",
        answered: request.state === "answered",
        replyEntryId: comment.reply_entry_id,
        general: comment.general,
      });
  return states;
}

/** The reply under which each request's result for a comment belongs, by outcome. */
export function outcomeReplies(
  requests: Request[],
): ReadonlyMap<string, string> {
  return new Map(
    requests.flatMap((request) =>
      request.comments.flatMap((comment): [string, string][] =>
        comment.reply_entry_id
          ? [
              [
                `${request.request_id}:${comment.discussion_id}`,
                comment.reply_entry_id,
              ],
            ]
          : [],
      ),
    ),
  );
}

/** Null until read, and for what is not a Design. */
export function useDesignRequests(
  artifactId: string | null,
  active: boolean,
): { found: DesignRequests | null; reload: () => void } {
  const { revision } = useChatFeature();
  const changes = useWorkspaceChange();
  const [asked, setAsked] = useState(0);
  const [read, setRead] = useState<{
    artifactId: string;
    found: DesignRequests;
  } | null>(null);
  useEffect(() => {
    if (!artifactId || !active) return;
    let current = true;
    designRequests.list(artifactId).then(
      (found) => current && setRead({ artifactId, found }),
      // Comments read without it; sending is offered once it can be read.
      () => {},
    );
    return () => {
      current = false;
    };
  }, [artifactId, active, revision, changes, asked]);
  return {
    found: read && read.artifactId === artifactId ? read.found : null,
    reload: () => setAsked((each) => each + 1),
  };
}
