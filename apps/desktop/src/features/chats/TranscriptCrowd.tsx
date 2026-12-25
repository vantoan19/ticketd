import { useContext, useState, type ReactNode } from "react";
import { Bot, ChevronDown, ChevronRight, Terminal } from "@/lib/icons";
import { BackgroundTasksContext } from "@/features/chats/background-task-context";
import type { TurnRow } from "@/features/chats/model";
import { SubAgentsContext } from "@/features/chats/sub-agent-context";

/** More than this many started together read as one line. */
export const CROWD = 6;

/** The states a crowd counts, in the order its line says them. */
const WORDS = [
  ["running", "running"],
  ["needs", "needs you"],
  ["completed", "done"],
  ["failed", "failed"],
  ["stopped", "stopped"],
  ["lost", "lost"],
] as const;
type State = (typeof WORDS)[number][0];

/** What a person has to see of a crowd while it is folded. */
const SHOWN: ReadonlySet<State> = new Set(["needs", "failed", "lost"]);

/** Crowds the person opened, for the session. */
const opened = new Map<string, boolean>();

/**
 * Sub-agents or background tasks started together: one line with their counts,
 * then only those that need the person or failed. The line opens to all of them.
 */
export function TranscriptCrowd({
  id,
  kind,
  rows,
  searched,
  children,
}: {
  id: string;
  kind: "sub-agents" | "background tasks";
  rows: TurnRow[];
  /** Find in Chat is inside: every row shows. */
  searched?: boolean;
  children: (row: TurnRow) => ReactNode;
}) {
  const branch = useContext(SubAgentsContext);
  const { tasks } = useContext(BackgroundTasksContext);
  const [toggled, setToggled] = useState(() => opened.get(id) ?? false);
  const open = toggled || Boolean(searched);
  const stateOf = (row: TurnRow): State => {
    if (row.kind === "sub_agent") {
      const at = branch(row.item.sub_agent);
      return at?.approval || at?.question ? "needs" : row.item.status;
    }
    if (row.kind !== "step") return "completed";
    const task = tasks.find((one) => one.tool_id === row.step.toolId);
    return task?.state ?? "completed";
  };
  // A sub-agent that ran again is one sub-agent, in the state of its last run.
  const states = new Map(
    rows.map((row) => [
      row.kind === "sub_agent" ? row.item.sub_agent : row.key,
      stateOf(row),
    ]),
  );
  const counted = [...states.values()];
  const words = [
    `${states.size} ${kind}`,
    ...WORDS.flatMap(([state, word]) => {
      const count = counted.filter((one) => one === state).length;
      return count ? [`${count} ${word}`] : [];
    }),
  ].join(" · ");
  const Icon = kind === "sub-agents" ? Bot : Terminal;
  const Chevron = open ? ChevronDown : ChevronRight;
  return (
    <>
      {/* A plain row, not a Button: the whole line is the target. */}
      <button
        type="button"
        className="chat-steps chat-subagent-crowd"
        aria-expanded={open}
        onClick={() => {
          opened.set(id, !toggled);
          setToggled(!toggled);
        }}
      >
        <span className="chat-row-icon" aria-hidden="true">
          <Icon size={16} />
        </span>
        <span className="chat-step-words">{words}</span>
        <Chevron size={14} className="chat-chevron" aria-hidden />
      </button>
      {rows.map((row) =>
        open || SHOWN.has(stateOf(row)) ? children(row) : null,
      )}
    </>
  );
}
