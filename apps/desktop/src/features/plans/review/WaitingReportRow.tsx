import type { KeyboardEvent } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Time } from "@/components/ui/time";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentsRead } from "@/features/agents/reads";
import type { WaitingPlanReport } from "@/lib/api/bindings/WaitingPlanReport";
import { useRead } from "@/lib/workspace-reads";

/** A Plan whose report waits for your answer, as one Inbox row. */
export function WaitingReportRow({
  report,
  onReview,
}: {
  report: WaitingPlanReport;
  onReview: () => void;
}) {
  const author = useRead(agentsRead, null).value?.find(
    (agent) => agent.name === report.agent,
  );
  // ↑/↓ move between rows, as in every Inbox row.
  const move = (event: KeyboardEvent<HTMLButtonElement>) => {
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
      <div className="inbox-entry">
        <span className="inbox-dot" />
        <button
          type="button"
          className="inbox-ticket"
          onClick={onReview}
          onKeyDown={move}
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
          </span>
          <span className="inbox-summary">
            <span className="inbox-agent-name">{report.agent ?? "Agent"}</span>{" "}
            reported the result, waiting for you
          </span>
        </button>
        <span className="inbox-trailing">
          <Time value={report.written_at} format="compact" focusable={false} />
        </span>
        <Button
          data-inbox-primary
          variant="outline"
          size="sm"
          aria-label={`Review ${report.plan_name}`}
          onClick={onReview}
        >
          Review
        </Button>
      </div>
    </li>
  );
}
