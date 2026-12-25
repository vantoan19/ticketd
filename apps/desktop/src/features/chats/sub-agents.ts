import type {
  ChatState,
  SubAgent,
  TranscriptItem,
} from "@/features/chats/client";
import {
  SUB_AGENT_ENDS_WITH_TURN,
  SUB_AGENT_WORDS,
  turns,
  type TranscriptPart,
} from "@/features/chats/model";

/** How a sub-agent's last run ended, when it did not simply finish or fail. */
export type Ending =
  | { kind: "stopped"; by: SubAgent["stopped_by"]; reason: string | null }
  | { kind: "lost"; resumable: boolean };

/** What the sub-agent's view derives from its Chat and transcript. */
export type SubAgentViewData = {
  agent: SubAgent;
  /** The sub-agents above it, outermost first: the crumbs between the Chat and it. */
  ancestors: SubAgent[];
  /** The Chat as its transcript reads it, with this sub-agent's own state. */
  chat: ChatState;
  /** The sub-agent's own items, in order. */
  items: TranscriptItem[];
  parts: TranscriptPart[];
  brief: { source: string; text: string | null; reported: boolean };
  ending: Ending | null;
  /** ticketd's note on what the harness does not report. */
  limits: boolean;
};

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
  const asked =
    agent.brief?.source === "sub_agent" || agent.parent
      ? `Asked by the sub-agent ${parent?.title ?? "that started it"}`
      : "Asked by the main agent";
  const text = agent.brief?.text?.trim() || null;
  const reported = agent.capabilities.brief;
  return {
    agent,
    ancestors,
    chat: viewChat,
    items: own,
    parts,
    brief: {
      source: asked,
      text:
        text ??
        (reported
          ? null
          : `${chat.harness.name} doesn't report what a sub-agent was asked.`),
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

/** "N sub-agents running". */
export const runningWords = (count: number) =>
  `${count} ${count === 1 ? "sub-agent" : "sub-agents"} running`;

/** The pill's words; one that waits for the person is not counted as running. */
export function stripWords(count: number, waiting: number) {
  if (waiting === 0) return runningWords(count);
  const needs = `${waiting} ${waiting === 1 ? "needs" : "need"} you`;
  return count > waiting
    ? `${runningWords(count - waiting)} · ${needs}`
    : `${waiting} ${waiting === 1 ? "sub-agent needs" : "sub-agents need"} you`;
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
