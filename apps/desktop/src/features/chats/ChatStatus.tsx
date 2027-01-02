import { useState } from "react";
import { CrossfadeText } from "@/components/ui/motion";
import { Spinner } from "@/components/ui/spinner";
import { StatusDot } from "@/components/ui/status-dot";
import type { ChatStatus as Status } from "@/features/chats/client";
import { FittedDetail } from "@/features/chats/FittedDetail";
import { needsYou } from "@/features/chats/model";
import { lead } from "@/lib/motion-tokens";

/**
 * A Chat's status in one line, with its dot and optional Working spinner.
 * The detail is muted and truncates before the status word. A newly visible
 * dot fades in before the word crossfades.
 */
export function ChatStatus({
  status,
  spinner = false,
  showCurrentStep = false,
}: {
  status: Status;
  /** Show the activity indicator beside Working. */
  spinner?: boolean;
  showCurrentStep?: boolean;
}) {
  // The rank, not the Turn: a handoff on its way works while no Turn runs.
  const working =
    status.rank === "working" &&
    (status.word === "Working" || status.word === "Stopping");
  const monitoring = status.rank === "monitoring";
  const signal = needsYou(status) || status.unseen || working || monitoring;
  const dot = needsYou(status)
    ? "attention"
    : status.unseen
      ? "unread"
      : monitoring
        ? "monitoring"
        : null;
  // The row has little room: "2 background tasks" reads "2 tasks" (decision 11).
  const detail =
    monitoring && status.detail
      ? status.detail.replace(/ background (tasks?)$/, " $1")
      : status.detail;
  const stepReplacesWorking =
    working &&
    status.word === "Working" &&
    showCurrentStep &&
    detail &&
    detail !== status.word;
  // A dot that was not there when the line was first drawn fades in.
  const [first] = useState(dot);
  const arrived = dot !== null && dot !== first;
  return (
    <span
      className="chat-status"
      data-signal={signal ? "" : undefined}
      data-arrived={arrived ? "" : undefined}
    >
      {dot && <StatusDot key={dot} tone={dot} size={6} />}
      {spinner && working && <Spinner size={12} aria-hidden="true" />}
      {stepReplacesWorking ? (
        <span className="sr-only">{status.word}, </span>
      ) : (
        <span className="chat-status-word">
          <CrossfadeText delay={arrived ? lead() : 0}>
            {status.word}
          </CrossfadeText>
        </span>
      )}
      {detail && (
        <FittedDetail
          detail={detail}
          working={working && spinner}
          preserveDetail={showCurrentStep}
          separator={!stepReplacesWorking}
        />
      )}
    </span>
  );
}
