import { useId, useState, type ReactNode } from "react";
import {
  ChevronDown,
  ChevronRight,
  CircleAlert,
  CircleCheck,
  CircleDashed,
} from "@/lib/icons";
import type { Turn, ViewStep } from "@/features/chats/model";
import { useReading } from "@/features/chats/use-transcript-scroll";

export function TurnChecks({
  turn,
  renderCheck,
}: {
  turn: Turn;
  renderCheck: (step: ViewStep, result: string, failed: boolean) => ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const reading = useReading();
  if (!turn.checks) return null;
  const { checks, changedCode, unclassifiedCommand } = turn.checks;
  const latest = checks.at(-1);
  if (!latest)
    return changedCode ? (
      <div className="chat-steps chat-report-row chat-files-summary">
        <span className="chat-row-icon" aria-hidden>
          <CircleDashed size={16} />
        </span>
        <span className="chat-step-words chat-files-summary-label">
          {unclassifiedCommand ? "No check results recorded" : "No checks ran"}
        </span>
      </div>
    ) : null;

  const failed = checks.filter((check) => check.status === "Failed");
  const incomplete = checks.filter(
    (check) => check.status !== "Passed" && check.status !== "Failed",
  );
  const shown = failed[0] ?? incomplete[0] ?? latest;
  const many = checks.length > 1;
  const late = checks.filter((check) => check.since).length;
  const since =
    many && late > 0 && !failed.length
      ? `${late} ran before the last change`
      : shown.since;
  const words = failed.length
    ? many
      ? `${failed.length} of ${checks.length} checks failed`
      : "Check failed"
    : incomplete.length
      ? many
        ? `${incomplete.length} of ${checks.length} checks incomplete`
        : `Check ${shown.status.toLowerCase()}`
      : many
        ? `${checks.length} checks passed`
        : "Check passed";
  const Icon = failed.length
    ? CircleAlert
    : incomplete.length
      ? CircleDashed
      : CircleCheck;
  const Chevron = open ? ChevronDown : ChevronRight;
  return (
    <div className="chat-files">
      <button
        type="button"
        className="chat-steps chat-report-row chat-files-summary"
        data-chat-checks-summary=""
        data-step-failed={failed.length ? "" : undefined}
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={(event) => {
          reading.keep(event.currentTarget, open ? undefined : id);
          setOpen(!open);
        }}
      >
        <span className="chat-row-icon" aria-hidden>
          <Icon size={16} />
        </span>
        <span className="chat-step-words">
          <span
            className="chat-files-summary-label"
            data-outcome={failed.length ? "" : undefined}
          >
            {words}
          </span>
        </span>
        <Chevron size={14} className="chat-chevron" aria-hidden />
        <span className="chat-file-counts">
          {[shown.label, shown.step.result, since].filter(Boolean).join(" · ")}
        </span>
      </button>
      {open && (
        <div className="chat-turn-rows" id={id}>
          {checks.map((check) =>
            renderCheck(
              check.step,
              [check.status, check.since].filter(Boolean).join(" · "),
              check.status === "Failed",
            ),
          )}
        </div>
      )}
    </div>
  );
}
