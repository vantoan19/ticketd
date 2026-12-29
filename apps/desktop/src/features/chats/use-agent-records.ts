/**
 * The reads an Agent's Chat shows beside its transcript. Each only reads, and a
 * failed read leaves that part out: the Chat works without it. A Chat with no
 * saved Agent asks for none of them.
 */
import { useCallback, useEffect, useMemo, useState } from "react";
import { agentsClient, type Agent } from "@/features/agents/client";
import { adviceClient, type Advice } from "@/lib/api/advice";
import { changes } from "@/lib/api/discussion-changes";
import { discussions, type DiscussionEntry } from "@/lib/api/discussions";
import {
  agentWork,
  type AgentWork,
  type MessageReferences,
} from "@/lib/api/agent-work";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { keepUnchanged } from "@/lib/workspace-reads";

/** `load` is read again when `key` or the Workspace changes; `null` reads nothing. */
function useQuietRead<T>(key: string | null, load: () => Promise<T>) {
  const change = useWorkspaceChange();
  const [read, setRead] = useState<{ value: T }>();
  const [version, setVersion] = useState(0);
  useEffect(() => {
    if (key === null) return;
    let current = true;
    load().then(
      (value) => current && setRead((last) => keepUnchanged(last, { value })),
      () => {},
    );
    return () => {
      current = false;
    };
    // `load` is named by `key`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, change, version]);
  const reload = useCallback(() => setVersion((current) => current + 1), []);
  // The last answer stays while a newer one is on its way.
  const value = key === null ? undefined : read?.value;
  return [value, reload] as const;
}

export function useAgentRecords(
  enabled: boolean,
): ReadonlyMap<string, Agent> | undefined {
  const [list] = useQuietRead(enabled ? "agents" : null, () =>
    agentsClient.list(),
  );
  return useMemo(
    () => (list ? new Map(list.map((agent) => [agent.id, agent])) : undefined),
    [list],
  );
}

export function useMessageReferences(
  chatId: string | null,
  messages: string | number,
): MessageReferences[] | undefined {
  return useQuietRead(chatId && `${chatId}:${messages}`, () =>
    agentWork.references(chatId ?? ""),
  )[0];
}

export function useAdvice(
  chatId: string | null,
  messages: number,
): readonly [Advice[] | undefined, () => void] {
  return useQuietRead(chatId && `${chatId}:${messages}`, () =>
    adviceClient.asked(chatId ?? ""),
  );
}

/** The record and words a discussion's Chat was asked about. */
export function useAskedPlace(
  discussionId: string | undefined,
): AgentWork | undefined {
  const [work] = useQuietRead(discussionId ?? null, () => agentWork.list());
  return work?.find((item) => item.request.discussion_id === discussionId);
}

/** What the person said on the record before the question that asked an Agent. */
export function useEarlierComments(
  discussionId: string,
  questionId: string | undefined,
): DiscussionEntry[] | undefined {
  return useQuietRead(
    questionId ? `${discussionId}:${questionId}` : null,
    async () => {
      const { entries } = await discussions.thread(discussionId);
      const asked = entries.findIndex((entry) => entry.id === questionId);
      return entries.slice(0, asked).filter((entry) => !entry.editing_agent);
    },
  )[0];
}

/** The change there is to read in a discussion, and what it has already become. */
export function useDiscussionResults(discussionId: string) {
  const [read, reload] = useQuietRead(`results:${discussionId}`, async () => {
    const [requested, { discussion }] = await Promise.all([
      changes.list(discussionId),
      discussions.thread(discussionId),
    ]);
    const open = requested.find(
      ({ request, check }) =>
        (check.state === "document_changed" ||
          check.state === "folder_changed") &&
        !discussion.outcomes.some(
          (outcome) => outcome.id === `${request.id}:${check.revision}`,
        ),
    );
    return {
      review:
        open &&
        (open.check.state === "folder_changed"
          ? "Review code change"
          : "Review edit"),
      outcomes: discussion.outcomes,
    };
  });
  return { review: read?.review, outcomes: read?.outcomes ?? [], reload };
}
