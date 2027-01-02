import { Check, Circle } from "lucide-react";
import type { KeyboardEvent } from "react";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Time } from "@/components/ui/time";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentsRead } from "@/features/agents/reads";
import { usePlanRecord } from "@/features/plans/record/use-plan-record";
import { UnreadDot } from "@/features/tickets/inbox-motion";
import type { WaitingPlanReport } from "@/lib/api/bindings/WaitingPlanReport";
import { useRead } from "@/lib/workspace-reads";

/** A Plan whose report waits for your answer, as one Inbox row. */
export function WaitingReportRow({
  report,
  current,
  disabledReason,
  onReview,
  onMark,
}: {
  report: WaitingPlanReport;
  /** J or K stands on this row. */
  current: boolean;
  disabledReason: string | null;
  onReview: () => void;
  onMark: (read: boolean, reportedAt: string) => void;
}) {
  const author = useRead(agentsRead, null).value?.find(
    (agent) => agent.name === report.agent,
  );
  // The report is an update of the Plan, so it is seen as the Plan's updates are.
  const { record } = usePlanRecord(report.plan_id);
  const latest = record?.latest_update?.reported_at;
  const read = !record?.unread;
  const markLabel = read ? "Mark unread" : "Mark read";
  const mark = () => {
    if (latest && !disabledReason) onMark(!read, latest);
  };
  const review = () => {
    if (!read) mark();
    onReview();
  };
  // E and ↑/↓, as in every Inbox row.
  const keys = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === "e" || event.key === "E") {
      event.preventDefault();
      event.stopPropagation();
      mark();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const rows = [
      ...(event.currentTarget
        .closest(".inbox-body")
        ?.querySelectorAll<HTMLElement>(".inbox-ticket") ?? []),
    ];
    const index = rows.indexOf(event.currentTarget);
    rows[index + (event.key === "ArrowDown" ? 1 : -1)]?.focus();
  };
  return (
    <li>
      <div
        className="inbox-entry"
        data-read={read}
        aria-current={current || undefined}
      >
        <span className="inbox-dot">
          <UnreadDot read={read} />
        </span>
        <button
          type="button"
          className="inbox-ticket"
          data-report={report.report}
          aria-keyshortcuts="E"
          onClick={review}
          onKeyDown={keys}
        >
          <span className="inbox-title-line">
            <span className="inbox-icon">
              {author ? (
                <AgentFace agent={author} size={18} />
              ) : (
                <DesktopIcon name="Bot" size={14} />
              )}
            </span>
            <span className="inbox-title">{report.plan_name}</span>
            {!read && <span className="sr-only">Unread</span>}
          </span>
          <span className="inbox-summary">
            <span className="inbox-agent-name">{report.agent ?? "Agent"}</span>{" "}
            reported the result, waiting for you
          </span>
        </button>
        <span className="inbox-trailing">
          <Time value={report.written_at} format="compact" focusable={false} />
          <span className="inbox-actions">
            <IconButton
              disabled={!!disabledReason}
              label={
                disabledReason ? `${markLabel} · ${disabledReason}` : markLabel
              }
              tooltipSide="top"
              aria-keyshortcuts="E"
              onClick={mark}
            >
              {read ? <Circle /> : <Check />}
            </IconButton>
          </span>
        </span>
        <Button
          data-inbox-primary
          variant="outline"
          size="sm"
          aria-label={`Review ${report.plan_name}`}
          onClick={review}
        >
          Review
        </Button>
      </div>
    </li>
  );
}
