/** Where the work changed hands, between the last answer and the next request. */
import { useId, type ReactNode } from "react";
import type { ItemOf } from "@/features/chats/client";
import type { RanOn } from "@/features/chats/handover/chat-context";
import type { HandoverParty } from "@/features/chats/handover/party";
import { nameOf, sameAgent } from "@/features/chats/handover/takes-over";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { formatTime } from "@/lib/format";
import "./handover.css";

function words(from: HandoverParty, to: HandoverParty) {
  const programs = from.harness.id !== to.harness.id;
  if (sameAgent(from, to))
    return (
      <>
        {to.agent ? (
          <>
            <strong>{to.agent.name}</strong> switched
          </>
        ) : (
          "Switched"
        )}{" "}
        from {from.harness.name} to <strong>{to.harness.name}</strong>
      </>
    );
  return (
    <>
      <strong>{nameOf(from)}</strong>
      {programs && ` (${from.harness.name})`} handed off to{" "}
      <strong>{nameOf(to)}</strong>
      {programs && ` (${to.harness.name})`}
    </>
  );
}

export function HandoverDivider({ item }: { item: ItemOf<"handover"> }) {
  const id = useId();
  return (
    <div
      className="chat-divider handover-divider"
      role="separator"
      aria-labelledby={`${id}-transition ${id}-time`}
    >
      <span>
        <span id={`${id}-transition`}>{words(item.from, item.to)}</span>
        <span id={`${id}-time`}>{formatTime(new Date(item.at))}</span>
      </span>
    </div>
  );
}

/** The Harness that answered, in a plain Chat that has used more than one. */
export function HarnessAuthor({
  ranOn,
  time,
}: {
  ranOn: RanOn;
  time?: ReactNode;
}) {
  return (
    <div className="agent-author">
      <HarnessMark
        harness={ranOn.harness.id}
        name={ranOn.harness.name}
        className="handover-mark"
        decorative
      />
      <strong>{ranOn.harness.name}</strong>
      {ranOn.model && <small>{ranOn.model}</small>}
      {time}
    </div>
  );
}
