import type {
  ChatState,
  SubAgent,
  TranscriptItem,
} from "@/features/chats/client";
import {
  SUB_AGENT_ENDS_WITH_TURN,
  SUB_AGENT_WORDS,
  lastOf,
  turns,
  type TranscriptPart,
} from "@/features/chats/model";
import { isContextInjectionStep } from "@/features/chats/stretch";
import { plural } from "@/lib/format";

/** How a sub-agent's last run ended, when it did not simply finish or fail. */
export type Ending =
  | { kind: "stopped"; by: SubAgent["stopped_by"]; reason: string | null }
  | { kind: "lost"; resumable: boolean };

/** Folded steps plus the final Result or Failure card for an ended sub-agent. */
export type SubAgentEndedSummary = (
  | { kind: "result"; text: string }
  | { kind: "failed"; reason: string | null }
  | { kind: "none" }
) & {
  foldLabel: string;
  hasFold: boolean;
  foldedParts: TranscriptPart[];
  resultItemId?: string | undefined;
  failureMarkerId?: string | undefined;
};

/** What the sub-agent's view derives from its Chat and transcript. */
export type SubAgentViewData = {
  agent: SubAgent;
  /** The Harness that ran it. */
  harness: Pick<ChatState["harness"], "id" | "name" | "mark_id">;
  /** The sub-agents above it, outermost first: the crumbs between the Chat and it. */
  ancestors: SubAgent[];
  /** The Chat as its transcript reads it, with this sub-agent's own state. */
  chat: ChatState;
  /** The sub-agent's own items, in order. */
  items: TranscriptItem[];
  parts: TranscriptPart[];
  brief: {
    source: string;
    fromSubAgent: boolean;
    text: string | null;
    reported: boolean;
  };
  ending: Ending | null;
  endedSummary: SubAgentEndedSummary | null;
  /** ticketd's note on what the harness does not report. */
  limits: boolean;
};

function buildEndedSummary(
  agent: SubAgent,
  own: TranscriptItem[],
  parts: TranscriptPart[],
): SubAgentEndedSummary | null {
  if (
    !agent.capabilities.end ||
    (agent.status !== "completed" && agent.status !== "failed")
  ) {
    return null;
  }
  const transcriptSteps = parts.reduce(
    (sum, part) =>
      part.kind === "turn"
        ? sum +
          part.turn.rows.filter(
            (row) => row.kind === "step" && !isContextInjectionStep(row.step),
          ).length
        : sum,
    0,
  );
  const stepsCount =
    agent.steps_count === undefined
      ? transcriptSteps
      : Math.max(agent.steps_count, transcriptSteps);
  const filesChanged = agent.files_changed ?? 0;
  const foldParts = [
    stepsCount > 0 ? plural(stepsCount, "step") : null,
    filesChanged > 0 ? `${plural(filesChanged, "file")} changed` : null,
  ].filter(Boolean);
  const foldLabel = foldParts.length > 0 ? foldParts.join(" · ") : "Steps";

  let resultItemId: string | undefined;
  let failureMarkerId: string | undefined;
  let outcome:
    | { kind: "result"; text: string }
    | { kind: "failed"; reason: string | null }
    | { kind: "none" } = { kind: "none" };

  if (agent.status === "completed") {
    const lastResponse = [...own]
      .reverse()
      .find(
        (item): item is Extract<TranscriptItem, { kind: "response" }> =>
          item.kind === "response" && item.state === "complete",
      );
    const resultText =
      agent.result?.trim() || lastResponse?.text.trim() || null;
    if (resultText) {
      outcome = { kind: "result", text: resultText };
      if (lastResponse && lastResponse.text.trim() === resultText) {
        resultItemId = lastResponse.id;
      }
    }
  } else {
    const lastFailure = [...own]
      .reverse()
      .find(
        (item): item is Extract<TranscriptItem, { kind: "marker" }> =>
          item.kind === "marker" && item.reason === "failed",
      );
    const reason = agent.detail?.trim() || lastFailure?.message?.trim() || null;
    outcome = { kind: "failed", reason };
    failureMarkerId = lastFailure?.id;
  }

  const foldedParts: TranscriptPart[] = [];
  for (const part of parts) {
    if (part.kind === "item") {
      if (part.item.id === resultItemId || part.item.id === failureMarkerId) {
        continue;
      }
      foldedParts.push(part);
      continue;
    }
    if (part.kind === "turn") {
      const { final: turnFinal, marker: turnMarker, ...rest } = part.turn;
      const final = turnFinal?.id === resultItemId ? undefined : turnFinal;
      const marker =
        turnMarker?.id === failureMarkerId ? undefined : turnMarker;
      if (
        rest.rows.length === 0 &&
        !final &&
        !marker &&
        !rest.plan &&
        !rest.files &&
        rest.changes.length === 0
      ) {
        continue;
      }
      foldedParts.push({
        ...part,
        turn: {
          ...rest,
          ...(final && { final }),
          ...(marker && { marker }),
        },
      });
      continue;
    }
    foldedParts.push(part);
  }

  return {
    ...outcome,
    foldLabel,
    hasFold: foldedParts.length > 0 || stepsCount > 0 || filesChanged > 0,
    foldedParts,
    resultItemId,
    failureMarkerId,
  };
}

/** The sub-agent's own items split by run, oldest first, in the order each run began. */
function runsOf(items: TranscriptItem[]) {
  const runs = new Map<string, TranscriptItem[]>();
  let latest = "";
  for (const item of items) {
    // An item with no run (a request asked outside any turn) belongs to the run going on.
    const key = item.turn_id ?? latest;
    latest = key;
    const run = runs.get(key);
    if (run) run.push(item);
    else runs.set(key, [item]);
  }
  return [...runs.values()];
}

/** Builds a sub-agent's view: its brief, its runs as turns, and how it ended. */
export function subAgentView(
  chat: ChatState,
  items: TranscriptItem[],
  id: string,
  now = Date.now(),
  path = agentBranches(chat.sub_agents, []).pathTo(id),
): SubAgentViewData | undefined {
  const agent = path.at(-1);
  if (!agent) return undefined;
  const ancestors = path.slice(0, -1);
  const own = items.filter((item) => item.owner === id);
  const running = agent.status === "running";
  const started = own.some((item) => item.kind !== "turn");
  const viewChat: ChatState = {
    ...chat,
    activity: running ? "working" : "idle",
    opening: null,
    stopping: false,
    problem: null,
    has_composer: false,
    queue: [],
    context: null,
    // Nothing of its work has come yet: it is starting.
    doing: running && !started ? { label: "Starting…", since: "" } : null,
  };
  const words = agent.capabilities.end
    ? SUB_AGENT_WORDS
    : SUB_AGENT_ENDS_WITH_TURN;
  const parts: TranscriptPart[] = [];
  runsOf(own).forEach((run, index) => {
    if (index > 0)
      parts.push({
        kind: "divider",
        key: `run:${run[0]?.id ?? index}`,
        label: run.some((item) => item.kind === "user" && !item.steer)
          ? "Resumed by you"
          : "Resumed by the main agent",
      });
    parts.push(...turns(run, viewChat, now, words));
  });
  const parent = ancestors.at(-1);
  const fromSubAgent =
    agent.brief?.source === "sub_agent" || Boolean(agent.parent);
  const asked = fromSubAgent
    ? parent?.title
      ? `Asked by ${parent.title}`
      : "Asked by another sub-agent"
    : "Asked by the main agent";
  const text = agent.brief?.text?.trim() || null;
  const reported = agent.capabilities.brief;
  // Its runs' Turns say which Harness it belongs to, whatever the Chat is on now.
  const wrote = lastOf(own, (item) => item.kind === "turn");
  const harness =
    wrote?.kind === "turn" &&
    wrote.harness &&
    wrote.harness.id !== chat.harness.id
      ? wrote.harness
      : chat.harness;
  return {
    agent,
    harness,
    ancestors,
    chat: viewChat,
    items: own,
    parts,
    brief: {
      source: asked,
      fromSubAgent,
      text:
        text ??
        (reported
          ? null
          : `${harness.name} doesn't report what a sub-agent was asked.`),
      reported: reported && text !== null,
    },
    ending:
      agent.status === "stopped"
        ? {
            kind: "stopped",
            by: agent.stopped_by,
            reason: agent.stop_reason ?? null,
          }
        : agent.status === "lost"
          ? { kind: "lost", resumable: agent.capabilities.resume }
          : null,
    endedSummary: buildEndedSummary(agent, own, parts),
    limits: !agent.capabilities.text && !agent.capabilities.end,
  };
}

/** The `data-sub-agent` value of the pill: going back from a view it opened returns focus here. */
export const STRIP_OPENER = "strip";

/** The running sub-agents, each parent before the ones it started. */
export function runningTree(agents: readonly SubAgent[]) {
  const list: { agent: SubAgent; depth: number }[] = [];
  function append(branch: AgentBranch, depth: number) {
    if (!branch.live) return;
    const running = branch.agent.status === "running";
    if (running) list.push({ agent: branch.agent, depth });
    for (const child of branch.children)
      append(child, running ? depth + 1 : depth);
  }
  for (const branch of agentBranches(agents, []).branches) append(branch, 0);
  return list;
}

/** "N sub-agents working". */
export const runningWords = (count: number) =>
  `${count} ${count === 1 ? "sub-agent" : "sub-agents"} working`;

/** The pill's words; waiting sub-agents lead before the count still working. */
export function stripWords(count: number, waiting: number) {
  if (waiting === 0) return runningWords(count);
  const needs = `${waiting} ${waiting === 1 ? "sub-agent needs" : "sub-agents need"} you`;
  return count > waiting ? `${needs} · ${count - waiting} working` : needs;
}

export type AgentBranch = {
  agent: SubAgent;
  depth: number;
  children: AgentBranch[];
  descendantCount: number;
  approval: boolean;
  needsApproval: boolean;
  /** It asks a question, or one below it does, and no approval says so first. */
  question: boolean;
  needsReply: boolean;
  live: boolean;
};

/** The Chat's reported parent tree and the pending approvals on its branches. */
export function agentBranches(
  agents: readonly SubAgent[],
  items: readonly TranscriptItem[],
) {
  const approvals = items.filter(
    (item) =>
      item.kind === "request" &&
      item.request === "approval" &&
      item.state === "pending",
  );
  const owners = new Set(approvals.map((item) => item.owner));
  const askers = new Set(
    items.flatMap((item) =>
      item.kind === "request" &&
      item.request === "question" &&
      item.state === "pending"
        ? [item.owner]
        : [],
    ),
  );
  const ids = new Set(agents.map((agent) => agent.id));
  const childrenOf = new Map<string, SubAgent[]>();
  const roots: SubAgent[] = [];
  for (const agent of agents) {
    const parent = agent.parent;
    if (!parent || !ids.has(parent) || parent === agent.id) {
      roots.push(agent);
      continue;
    }
    const children = childrenOf.get(parent) ?? [];
    children.push(agent);
    childrenOf.set(parent, children);
  }
  const visited = new Map<
    string,
    { branch: AgentBranch; parent: string | null }
  >();
  function makeBranch(
    agent: SubAgent,
    depth: number,
    parent: string | null,
  ): AgentBranch {
    const approval = owners.has(agent.id);
    const question = !approval && askers.has(agent.id);
    const branch: AgentBranch = {
      agent,
      depth,
      children: [],
      descendantCount: 0,
      approval,
      needsApproval: approval,
      question,
      needsReply: question,
      live: agent.status === "running",
    };
    visited.set(agent.id, { branch, parent });
    for (const child of childrenOf.get(agent.id) ?? []) {
      if (visited.has(child.id)) continue;
      const next = makeBranch(child, depth + 1, agent.id);
      branch.children.push(next);
      branch.descendantCount += 1 + next.descendantCount;
      branch.needsApproval ||= next.needsApproval;
      branch.needsReply ||= next.needsReply;
      branch.live ||= next.live;
    }
    return branch;
  }
  const branches: AgentBranch[] = [];
  // If a report gives us a loop, show the agents once with a usable path.
  for (const agent of [...roots, ...agents]) {
    if (!visited.has(agent.id)) branches.push(makeBranch(agent, 1, null));
  }
  function pathTo(id: string) {
    const path: SubAgent[] = [];
    for (
      let node = visited.get(id);
      node;
      node = node.parent ? visited.get(node.parent) : undefined
    )
      path.push(node.branch.agent);
    return path.reverse();
  }
  const branchOf = (id: string) => visited.get(id)?.branch;
  return { branches, approvalCount: approvals.length, pathTo, branchOf };
}
