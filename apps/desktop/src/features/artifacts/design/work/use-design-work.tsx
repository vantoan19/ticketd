/**
 * Who works on one Design: what the Workspace recorded, and each of those Chats as it
 * stands. The canvas's marks, line, card and notice all read this and nothing else.
 */
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useChatClient, type ChatState } from "@/features/chats/client";
import type { PendingRequest } from "@/features/chats/model";
import { useChat, useChatFeature } from "@/features/chats/use-chats";
import { useAgents } from "@/features/discussions/use-agents";
import { designWork, type DesignWorkJob } from "@/lib/api/design-work";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { skip, useRead } from "@/lib/workspace-reads";
import { artifactAttemptRead } from "../../writing/writing-reads";
import { WorkContext, type Work, type WorkJob } from "./context";

type Seen = { chat: ChatState; pending: PendingRequest[] };

/** Follows one Chat, so that several can be followed at once. */
function Watch({
  chatId,
  report,
}: {
  chatId: string;
  report: (chatId: string, seen: Seen) => void;
}) {
  const { snapshot } = useChat(chatId);
  useLayoutEffect(() => {
    if (!snapshot) return;
    report(chatId, {
      chat: snapshot.chat,
      pending: snapshot.items.filter(
        (item): item is PendingRequest =>
          item.kind === "request" && item.state === "pending",
      ),
    });
  }, [chatId, snapshot, report]);
  return null;
}

/** Read again when a Chat or an unfinished version moves; nothing is polled. */
function useJobs(artifactId: string | null, chats: string) {
  const { revision } = useChatFeature();
  const changes = useWorkspaceChange();
  const [asked, setAsked] = useState(0);
  const [read, setRead] = useState<{
    artifactId: string;
    jobs: DesignWorkJob[];
  }>();
  useEffect(() => {
    if (!artifactId) return;
    let current = true;
    designWork.get(artifactId).then(
      ({ jobs }) => current && setRead({ artifactId, jobs }),
      // The canvas reads without it.
      () => {},
    );
    return () => {
      current = false;
    };
  }, [artifactId, revision, changes, asked, chats]);
  return {
    jobs: read?.artifactId === artifactId ? read.jobs : EMPTY,
    reload: useCallback(() => setAsked((n) => n + 1), []),
  };
}
const EMPTY: DesignWorkJob[] = [];

export function DesignWorkProvider({
  artifactId: design,
  versionId,
  titles,
  children,
}: {
  /** Null until the Design can be drawn: nothing is read before that. */
  artifactId: string | null;
  versionId: string;
  /** The titles of the screens and states, by ID. */
  titles: ReadonlyMap<string, string>;
  children: ReactNode;
}) {
  const client = useChatClient();
  const agents = useAgents(!!design);
  const [seen, setSeen] = useState<ReadonlyMap<string, Seen>>(new Map());
  const report = useCallback(
    (chatId: string, next: Seen) =>
      setSeen((now) => new Map(now).set(chatId, next)),
    [],
  );
  // A turn that starts, waits or ends is a new state of the Design's work.
  const moved = [...seen]
    .map(
      ([id, { chat, pending }]) =>
        `${id}:${chat.activity}:${chat.queue.length}:${pending.length}`,
    )
    .join(",");
  const { jobs, reload } = useJobs(design, moved);
  const chatIds = [...new Set(jobs.map((job) => job.chat_id))];
  // A screen still being drawn is named only by the unfinished version.
  const attempt = jobs.filter((job) => job.attempt_id).at(-1)?.attempt_id;
  const unfinished = useRead(artifactAttemptRead, attempt ?? skip).value;
  const work = useMemo<Work | null>(() => {
    if (!design) return null;
    const full: WorkJob[] = jobs.map((job) => {
      const found = seen.get(job.chat_id);
      return {
        ...job,
        chat: found?.chat,
        pending: found?.pending ?? [],
        agent: agents?.find((agent) => agent.id === job.agent_id),
        name:
          agents?.find((agent) => agent.id === job.agent_id)?.name ??
          found?.chat.harness.name ??
          "An Agent",
      };
    });
    const drawn =
      unfinished && unfinished.id === attempt ? unfinished.design : null;
    const added = new Map(
      [...(drawn?.screens ?? []), ...(drawn?.states ?? [])]
        .filter((each) => !titles.has(each.id))
        .map((each) => [each.id, each.title]),
    );
    return {
      artifactId: design,
      versionId,
      jobs: full,
      titles: new Map([...titles, ...added]),
      added: new Set(added.keys()),
      client,
      reload,
    };
  }, [
    design,
    versionId,
    jobs,
    seen,
    agents,
    titles,
    attempt,
    unfinished,
    client,
    reload,
  ]);
  return (
    <WorkContext.Provider value={work}>
      {chatIds.map((id) => (
        <Watch key={id} chatId={id} report={report} />
      ))}
      {children}
    </WorkContext.Provider>
  );
}
