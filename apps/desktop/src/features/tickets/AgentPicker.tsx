import {
  useEffect,
  useEffectEvent,
  useRef,
  useState,
  type ReactElement,
} from "react";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { ChoiceList, type Choice } from "@/components/ui/choice-list";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
  PopoverFooter,
  PopoverTrigger,
} from "@/components/ui/popover";
import { useStatusLine } from "@/components/ui/use-status-line";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentsRead } from "@/features/agents/reads";
import { client, type AssignedAgent, type Ticket } from "@/lib/api/client";
import { failureText } from "@/lib/api/describe-failure";
import { useRead } from "@/lib/workspace-reads";
import {
  askForNewAgent,
  returnFocus,
  stopPickingAgent,
  useAgentPicking,
  useNewAgentWanted,
} from "./agent-picking";
import { useStartAgent, useWorkingChat } from "./agent-start";
import "./agent-picker.css";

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

type Picked = Pick<
  Ticket,
  "id" | "reference" | "project_id" | "assigned_agent"
>;
type Props = {
  ticket: Picked;
  /** Saves reach the open screens through this. */
  refresh: (returned: Ticket) => Promise<void>;
  close: () => void;
};

/** Pick, then say whether work starts. Assign alone never starts anything. */
function Choices({ ticket, refresh, close }: Props) {
  const { reference } = ticket;
  const current = ticket.assigned_agent;
  const gone = current && !current.available ? current : undefined;
  const agents = useRead(agentsRead, null).value;
  const [used, setUsed] = useState<string[]>();
  const [picked, setPicked] = useState<string | undefined>(
    gone ? undefined : current?.id,
  );
  const root = useRef<HTMLDivElement>(null);
  const line = useStatusLine();
  const start = useStartAgent();
  const working = useWorkingChat(ticket.id, current?.id);
  useEffect(() => {
    let active = true;
    // Only the order depends on it: without it the Agents stay by name.
    void client
      .projectAgents(ticket.project_id)
      .then((ids) => active && setUsed(ids))
      .catch(() => active && setUsed([]));
    return () => {
      active = false;
    };
  }, [ticket.project_id]);

  async function write(to: string | null, from: string | null) {
    await refresh(
      await client.changeTicket(reference, {
        assigned_agent: to,
        expected_assigned_agent: from,
      }),
    );
  }
  function assign(to: string | null, message: string) {
    const from = current?.id ?? null;
    close();
    if (to === from) return;
    write(to, from)
      .then(() => line.show({ message, undo: () => write(from, to) }))
      .catch((reason: unknown) =>
        line.show({
          message: failureText(reason, "assign the Agent"),
          tone: "error",
        }),
      );
  }

  const choice = agents?.find(({ id }) => id === picked);
  const assignChoice = () => {
    if (choice)
      assign(
        choice.id,
        `Assigned ${reference} to ${choice.name}. No work has started.`,
      );
  };
  async function assignAndStart() {
    if (!choice) return;
    const from = current?.id ?? null;
    close();
    if (choice.id !== from) {
      try {
        await refresh(
          await client.assignAgentToStart(reference, choice.id, from),
        );
      } catch (reason) {
        line.show({
          message: failureText(reason, "assign the Agent"),
          tone: "error",
        });
        return;
      }
    }
    await start(reference, choice);
  }
  const rank = (id: string) => (used?.includes(id) ? 0 : 1);
  const choices: Choice[] = [...(agents ?? [])]
    .sort((a, b) => rank(a.id) - rank(b.id))
    .map((agent) => ({
      value: agent.id,
      label: `${agent.name} · @${agent.handle}`,
      reason: agent.description,
      icon: <AgentFace agent={agent} size={24} />,
    }));
  return (
    <div
      ref={root}
      // ↵ on the picked row assigns, with Ctrl it also starts; on another row
      // it picks that one.
      onKeyDownCapture={(event) => {
        if (
          event.key !== "Enter" ||
          event.nativeEvent.isComposing ||
          !(event.target instanceof HTMLInputElement)
        )
          return;
        const row = root.current?.querySelector<HTMLElement>(
          '[cmdk-item][data-selected="true"]',
        )?.dataset.value;
        if (!choice || (row && row !== picked)) return;
        event.preventDefault();
        event.stopPropagation();
        if (event.ctrlKey || event.metaKey) void assignAndStart();
        else assignChoice();
      }}
    >
      {/* Listed once in order, so that the highlight starts on the first row. */}
      {agents && used && (
        <ChoiceList
          label="Agents"
          size="tall"
          searchPlaceholder="Search Agents"
          selected={picked ?? (gone ? "removed" : "")}
          groups={choices}
          onSelect={(id) => {
            if (id) setPicked(id);
            else
              assign(
                null,
                working
                  ? `${reference} has no Agent now. ${current?.name} keeps working in its Chat.`
                  : `${reference} has no Agent now`,
              );
          }}
          {...(current && {
            clear: {
              value: "",
              label: "No Agent",
              icon: (
                <span className="agent-picker-none">
                  <DesktopIcon name="X" size={14} />
                </span>
              ),
            },
          })}
          notice={
            gone
              ? gone.name
                ? `${gone.name} was removed. Pick another Agent.`
                : "This Agent is not on this computer. Pick another Agent."
              : working && choice && choice.id !== current?.id
                ? `${current?.name} keeps working in its Chat.`
                : undefined
          }
          empty={agents.length ? "No matches" : "No Agents yet"}
        />
      )}
      <PopoverFooter
        trailing={
          agents?.length === 0 ? (
            <Button
              size="compact"
              onClick={() => {
                close();
                askForNewAgent();
              }}
            >
              New Agent…
            </Button>
          ) : (
            <>
              <Button
                size="compact"
                variant="outline"
                disabled={!choice}
                onClick={assignChoice}
              >
                Assign<ButtonKeyHint>↵</ButtonKeyHint>
              </Button>
              <Button
                size="compact"
                disabled={!choice}
                onClick={() => void assignAndStart()}
              >
                Assign and start<ButtonKeyHint>Ctrl ↵</ButtonKeyHint>
              </Button>
            </>
          )
        }
      />
    </div>
  );
}

/** The picker under a ticket's Agent property. */
export function AgentPicker({
  trigger,
  open,
  onOpenChange,
  ...props
}: Omit<Props, "close"> & {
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
        {open && <Choices {...props} close={() => onOpenChange(false)} />}
      </PopoverContent>
    </Popover>
  );
}

/** The picker the A key opens on a card or a row, where no Properties are. */
export function AgentPickerHost({
  newAgent,
  refresh,
}: Pick<Props, "refresh"> & { newAgent: () => void }) {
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
          <Choices ticket={ticket} refresh={refresh} close={stopPickingAgent} />
        )}
      </PopoverContent>
    </Popover>
  );
}
