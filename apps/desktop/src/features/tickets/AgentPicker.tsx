import {
  useEffect,
  useEffectEvent,
  useRef,
  useState,
  type ReactElement,
} from "react";
import { lazyView } from "@/app/lazy-view";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { useStatusLine } from "@/components/ui/use-status-line";
import { AgentFace } from "@/features/agents/AgentFace";
import { client, type AssignedAgent, type Ticket } from "@/lib/api/client";
import { failureText } from "@/lib/api/describe-failure";
import {
  askForNewAgent,
  returnFocus,
  stopPickingAgent,
  useAgentPicking,
  useNewAgentWanted,
} from "./agent-picking";
import type { AgentPickerChoicesProps } from "./AgentPickerChoices";
import "./agent-picker.css";

const LazyAgentPickerChoices = lazyView(() =>
  import("./AgentPickerChoices").then((module) => module.AgentPickerChoices),
);

/** The face of an assigned Agent; an outlined gray robot once it is unavailable. */
export function AssignedFace({
  agent,
  size = 18,
}: {
  agent: AssignedAgent;
  size?: 18 | 20;
}) {
  return agent.available ? (
    <AgentFace agent={agent} size={size} />
  ) : (
    <span className="agent-gone" data-size={size} aria-hidden="true">
      <DesktopIcon name="Bot" size="inherit" />
    </span>
  );
}

/** The picker under a ticket's Agent property. */
export function AgentPicker({
  trigger,
  open,
  onOpenChange,
  ...props
}: Omit<AgentPickerChoicesProps, "close"> & {
  trigger: ReactElement;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  return (
    <Popover open={open} onOpenChange={onOpenChange}>
      <PopoverTrigger asChild>{trigger}</PopoverTrigger>
      <PopoverContent
        align="end"
        alignOffset={-72}
        variant="list"
        data-choices=""
        data-agent-picker=""
        aria-label="Agent"
        onCloseAutoFocus={returnFocus}
        // The Add property menu hands focus back to its button as it closes.
        onFocusOutside={(event) => event.preventDefault()}
      >
        {open && (
          <LazyAgentPickerChoices
            {...props}
            close={() => onOpenChange(false)}
          />
        )}
      </PopoverContent>
    </Popover>
  );
}

/** The picker the A key opens on a card or a row, where no Properties are. */
export function AgentPickerHost({
  newAgent,
  refresh,
}: Pick<AgentPickerChoicesProps, "refresh"> & { newAgent: () => void }) {
  const openNewAgent = useEffectEvent(newAgent);
  const wanted = useNewAgentWanted();
  useEffect(() => {
    if (!wanted) return;
    askForNewAgent(false);
    openNewAgent();
  }, [wanted]);
  const picking = useAgentPicking();
  const here =
    picking && !picking.anchor.dataset.agentProperties ? picking : null;
  // Read for one asking, so that an earlier read is never shown.
  const [read, setRead] = useState<{ for: object; ticket: Ticket }>();
  const anchor = useRef<HTMLElement | null>(null);
  const line = useStatusLine();
  useEffect(() => {
    if (!here) return;
    // Kept while the popover closes, so that focus can go back to the card.
    anchor.current = here.anchor;
    let active = true;
    void LazyAgentPickerChoices.preload({ speculative: true }).catch(() => {});
    void client
      .showTicket(here.reference)
      .then((ticket) => {
        if (!active) return;
        // A request that can't be shown must not wait for the ticket's return.
        if (ticket.trashed) stopPickingAgent();
        else setRead({ for: here, ticket });
      })
      .catch((reason: unknown) => {
        if (!active) return;
        line.show({
          message: failureText(reason, "load the ticket"),
          tone: "error",
        });
        stopPickingAgent();
      });
    return () => {
      active = false;
    };
  }, [here, line]);
  const ticket = read && read.for === here ? read.ticket : undefined;
  const open = !!ticket;
  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        if (!next) stopPickingAgent();
      }}
    >
      <PopoverAnchor virtualRef={anchor as React.RefObject<HTMLElement>} />
      <PopoverContent
        align="start"
        variant="list"
        data-choices=""
        data-agent-picker=""
        aria-label="Agent"
        onCloseAutoFocus={returnFocus}
      >
        {ticket && (
          <LazyAgentPickerChoices
            ticket={ticket}
            refresh={refresh}
            close={stopPickingAgent}
          />
        )}
      </PopoverContent>
    </Popover>
  );
}
