import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Tooltip } from "@/components/ui/tooltip";
import type { PullRequestAttention } from "./use-pull-request-attention";
import "@/components/ui/surface-roles/tickets-pull-request-attention.css";

function ticketButton(anchor: HTMLElement) {
  // The compact list caption sits beside its row button. The wide list and
  // board put the same flag inside their buttons.
  return (
    anchor.closest("button") ??
    anchor
      .closest("li")
      ?.querySelector<HTMLButtonElement>("button.ticket-row") ??
    null
  );
}

export function PullRequestAttentionFlag({
  attention,
  labelClassName,
}: {
  attention: PullRequestAttention;
  labelClassName?: string;
}) {
  const iconName =
    attention.kind === "checks_failed" ? "CircleX" : "MessageSquareWarning";
  return (
    <Tooltip content={attention.description} focusTarget={ticketButton}>
      <span
        className="inline-flex min-w-0 max-w-full items-center gap-1.5"
        data-pr-attention={attention.kind}
        aria-hidden="true"
      >
        <span className="ticket-pr-attention-icon inline-flex shrink-0">
          <DesktopIcon name={iconName} size={13} />
        </span>
        <span className={labelClassName}>{attention.label}</span>
      </span>
    </Tooltip>
  );
}
