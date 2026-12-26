import type { ReactNode } from "react";
import { StatusDot } from "@/components/ui/status-dot";
import { dayTime, type AgentItem } from "@/features/agents/activity";

/** The word at the end of a row that wants a look. */
function itemSignal(item: AgentItem) {
  if (item.group === "needs") return "attention";
  if (item.unseen) return "unread";
  return null;
}

/** One Chat of an Agent in a list of recent work. */
export function RecentRow({
  lead,
  title,
  line,
  item,
  onOpen,
}: {
  lead: ReactNode;
  title: string;
  line: ReactNode;
  item: AgentItem;
  onOpen: () => void;
}) {
  const signal = itemSignal(item);
  return (
    <li>
      <button type="button" className="agent-recent" onClick={onOpen}>
        <span className="agent-row-lead">{lead}</span>
        <span className="agent-row-text">
          <strong>{title}</strong>
          <small>{line}</small>
        </span>
        {(signal || item.group === "working" || item.group === "waiting") && (
          <span className="agent-row-state">
            {signal && <StatusDot tone={signal} />}
            {item.state}
          </span>
        )}
        <time dateTime={item.at}>{dayTime(item.at)}</time>
      </button>
    </li>
  );
}
