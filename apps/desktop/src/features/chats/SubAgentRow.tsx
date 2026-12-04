import { Fragment, memo, useContext, useId } from "react";
import { Bot, ChevronRight, LoaderCircle } from "lucide-react";
import { Tooltip } from "@/components/ui/tooltip";
import type { ItemOf, SubAgent } from "@/features/chats/client";
import { subAgentLabel, subAgentSuffix } from "@/features/chats/model";
import { SubAgentsContext } from "@/features/chats/sub-agent-context";
import { useNow } from "@/features/chats/use-now";
import { plural } from "@/lib/format";

const STOPPERS = {
  person: "Stopped by you",
  ticketd: "Stopped by ticketd",
  main_agent: "Stopped by the main agent",
} as const;

/** Additional context for the row, when the harness reported it. */
function tooltipOf(row: ItemOf<"sub_agent">, record: SubAgent | undefined) {
  const parts = [
    "Sub-agent",
    record?.type,
    row.status === "stopped" && row.stopped_by && STOPPERS[row.stopped_by],
  ].filter(Boolean);
  return parts.length > 1 ? parts.join(" · ") : undefined;
}

/**
 * One run of a sub-agent. Its current step or work totals sit under its title
 * and outcome. The whole row opens the sub-agent's view.
 */
export const SubAgentRow = memo(function SubAgentRow({
  item,
  onOpen,
}: {
  item: ItemOf<"sub_agent">;
  onOpen:
    ((item: ItemOf<"sub_agent">, origin: HTMLElement) => void) | undefined;
}) {
  const records = useContext(SubAgentsContext);
  const record = records.find((one) => one.id === item.sub_agent);
  const detailId = useId();
  // A running sub-agent spins whether or not its parent turn has ended.
  const running = item.status === "running";
  const now = useNow(running);
  const title = record?.title ?? "Sub-agent";
  const suffix = subAgentSuffix(item, record, now);
  const model = record?.capabilities.model ? record.model : undefined;
  const nested = records.filter((one) => one.parent === item.sub_agent).length;
  const latest = record?.runs === item.run;
  const detail =
    !record || !latest
      ? undefined
      : running
        ? record.current_step
        : [
            record.steps_count > 0 && plural(record.steps_count, "step"),
            record.files_changed > 0 &&
              `${plural(record.files_changed, "file")} changed`,
            record.runs > 1 &&
              (record.steps_count > 0 || record.files_changed > 0) &&
              `across ${plural(record.runs, "run")}`,
          ]
            .filter(Boolean)
            .join(" · ");
  const description = [
    model && `${detailId}-model`,
    nested > 0 && `${detailId}-nested`,
    detail && detailId,
  ]
    .filter(Boolean)
    .join(" ");
  return (
    <Tooltip content={tooltipOf(item, record)} side="right">
      <button
        type="button"
        className="chat-steps chat-subagent"
        data-anchor={`sub-agent:${item.id}`}
        data-sub-agent={item.id}
        data-state={item.status}
        data-running={running ? "" : undefined}
        aria-label={subAgentLabel(title, item, record, now)}
        aria-describedby={description || undefined}
        onClick={(event) => onOpen?.(item, event.currentTarget)}
      >
        <span className="chat-row-icon" aria-hidden="true">
          <Bot size={16} />
        </span>
        <span className="chat-subagent-lines">
          <span className="chat-step-words" data-line="">
            <span className="chat-subagent-title">{title}</span>
            {model && (
              <span id={`${detailId}-model`} className="chat-subagent-model">
                <span aria-hidden>· </span>
                {model}
              </span>
            )}
            <span className="chat-step-suffix">
              {nested > 0 && (
                <>
                  <span aria-hidden> · </span>
                  <span id={`${detailId}-nested`}>{nested} nested</span>
                </>
              )}
              {suffix.map((part) => (
                <Fragment key={part.text}>
                  <span aria-hidden> · </span>
                  <span data-outcome={part.outcome ? "" : undefined}>
                    {part.text}
                  </span>
                </Fragment>
              ))}
            </span>
          </span>
          {detail && (
            <span id={detailId} className="chat-subagent-detail">
              {detail}
            </span>
          )}
        </span>
        {running && (
          <span className="chat-row-icon" aria-hidden="true">
            <LoaderCircle size={12} className="chat-spin" />
          </span>
        )}
        <ChevronRight size={14} className="chat-chevron" aria-hidden />
      </button>
    </Tooltip>
  );
});
