import { CircleX, MessageSquareWarning } from "lucide-react";
import { Tooltip } from "@/components/ui/tooltip";
import type { PullRequestAttention } from "./use-pull-request-attention";
import "@/components/ui/surface-roles/tickets-pull-request-attention.css";

export function PullRequestAttentionFlag({
  attention,
  labelClassName,
}: {
  attention: PullRequestAttention;
  labelClassName?: string;
}) {
  const Icon =
    attention.kind === "checks_failed" ? CircleX : MessageSquareWarning;
  return (
    <Tooltip content={attention.description}>
      <span
        className="inline-flex min-w-0 max-w-full items-center gap-1.5"
        data-pr-attention={attention.kind}
        aria-hidden="true"
      >
        <Icon size={13} className="ticket-pr-attention-icon shrink-0" />
        <span className={labelClassName}>{attention.label}</span>
      </span>
    </Tooltip>
  );
}
