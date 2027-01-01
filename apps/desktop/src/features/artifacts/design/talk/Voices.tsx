/** Your words at the right, an Agent's at the left with name and mark. */
import { RunningTime } from "../../writing/RunningTime";
import type { ReactNode } from "react";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Time } from "@/components/ui/time";
import { Tooltip } from "@/components/ui/tooltip";
import { AgentFace } from "@/features/agents/AgentFace";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useAgents } from "@/features/discussions/use-agents";
import type { TalkPin } from "@/lib/api/design-conversation";
import { useTalkActions, whereIn } from "./actions";

export function Mine({
  from,
  children,
  note = false,
}: {
  /** Where it was said, or who it went to. */
  from?: ReactNode;
  children: ReactNode;
  note?: boolean;
}) {
  return (
    <div className="talk-mine">
      <div className="talk-bubble">
        {from && <span className="talk-from">{from}</span>}
        {children}
      </div>
      {note && <p className="talk-quiet">Only a note</p>}
    </div>
  );
}

export function Theirs({
  by,
  agentId,
  harness,
  at,
  onOpen,
  children,
  doing,
  since,
}: {
  by: string;
  agentId?: string | null;
  harness?: string | undefined;
  at?: string | null;
  /** Its Chat, where every step is. */
  onOpen?: (() => void) | undefined;
  children?: ReactNode;
  /** What it is doing now, while it works. */
  doing?: string | undefined;
  /** When that began: how long it has run is said at the right. */
  since?: string | null | undefined;
}) {
  const agents = useAgents(!!agentId);
  const agent = agents?.find((each) => each.id === agentId);
  return (
    <div className="talk-theirs">
      <div className="talk-by" role={doing ? "status" : undefined}>
        <span className="talk-face">
          {agent ? (
            <AgentFace agent={agent} size={24} />
          ) : (
            <HarnessMark harness={harness} name={by} decorative />
          )}
        </span>
        {onOpen ? (
          <Tooltip content="Open its Chat">
            <button type="button" onClick={onOpen}>
              {by}
            </button>
          </Tooltip>
        ) : (
          <b>{by}</b>
        )}
        {doing && (
          <>
            <span>{doing}</span>
            <span className="talk-spin" aria-hidden="true" />
          </>
        )}
        {at && !doing && <Time value={at} format="compact" />}
        {doing && since && (
          // Read once with the words, not every second.
          <span aria-hidden="true">
            <RunningTime since={since} />
          </span>
        )}
      </div>
      {children}
    </div>
  );
}

/** A short line in the middle: approved, stopped, restored. */
export function TalkEvent({
  icon,
  children,
}: {
  icon: DesktopIconName;
  children: ReactNode;
}) {
  return (
    <p className="talk-event">
      <DesktopIcon name={icon} />
      {children}
    </p>
  );
}

/** A comment's pin as it stands on the canvas: a check once it is resolved. */
export function Sign({ pin }: { pin: TalkPin }) {
  const { numberOf } = useTalkActions();
  const number = pin.resolved ? undefined : numberOf(pin.discussion_id);
  return (
    <span className="talk-sign" aria-hidden="true">
      {pin.resolved ? (
        <DesktopIcon name="CircleCheck" />
      ) : number === undefined ? (
        <DesktopIcon name="MessageSquare" />
      ) : (
        <span className="design-anchor">{number}</span>
      )}
    </span>
  );
}

/** A comment in a message: its pin, your words, and what they are about. */
export function Pinned({ pin, current }: { pin: TalkPin; current: boolean }) {
  const { goTo, resolve, versionNumber, moveOf } = useTalkActions();
  const move = moveOf?.(pin);
  const artifact = pin.pinned?.artifact;
  const where = pin.pinned ? whereIn(pin.pinned.locator) : [];
  const number = artifact && versionNumber(artifact.version_id);
  return (
    <div className="talk-pin-row">
      <button
        type="button"
        className="talk-pinned"
        data-discussion={pin.discussion_id}
        aria-current={current || undefined}
        aria-label={[
          pin.resolved ? "Resolved comment" : "Comment",
          pin.words,
          ...where,
          number ? `v${number}` : "",
        ]
          .filter(Boolean)
          .join(", ")}
        onClick={() => goTo(pin)}
      >
        <Sign pin={pin} />
        <span>
          {pin.words}
          {where.length > 0 && (
            <small>
              {where.map((part, index) => (
                <span key={index}>
                  {index > 0 && "· "}
                  {part}
                </span>
              ))}
            </small>
          )}
        </span>
      </button>
      {move && (
        <div className="talk-move">
          <Button
            type="button"
            variant="edge"
            size="compact"
            onClick={move.run}
          >
            {move.label}
          </Button>
        </div>
      )}
      {pin.shared && (
        <span className="talk-resolve">
          <IconButton
            label={pin.resolved ? "Reopen comment" : "Resolve comment"}
            onClick={() => resolve(pin.discussion_id, !pin.resolved)}
          >
            <DesktopIcon name={pin.resolved ? "Circle" : "CircleCheck"} />
          </IconButton>
        </span>
      )}
    </div>
  );
}
