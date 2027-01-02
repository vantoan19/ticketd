/** Who can take over, in the recipient menu, the Chat's own menu and its cards. */
import { useContext, type PointerEvent } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { AgentFace } from "@/features/agents/AgentFace";
import {
  AgentChatContext,
  useAgentProfile,
} from "@/features/chats/agent-chat-context";
import { useChatClient } from "@/features/chats/client";
import { HandoverChatContext } from "@/features/chats/handover/chat-context";
import type { HandoverParty } from "@/features/chats/handover/party";
import {
  pickHandover,
  useHandoverChoices,
} from "@/features/chats/handover/use-handover";
import {
  modelName,
  useHarnessModels,
} from "@/features/chats/handover/use-harness-models";
import { useAgentRecords } from "@/features/chats/use-agent-records";
import { HarnessMark } from "@/features/chats/HarnessMark";
import "./handover.css";

interface Destination {
  to: HandoverParty;
  /** An Agent by itself, or a Harness with whoever is responsible. */
  kind: "agent" | "harness";
  refused?: string | undefined;
}

function Face({ destination }: { destination: Destination }) {
  const { to, kind } = destination;
  const agent = kind === "agent" ? to.agent : undefined;
  const profile = useAgentProfile(agent ?? { id: "", name: "" });
  return agent ? (
    <AgentFace agent={profile} size={20} />
  ) : (
    <HarnessMark
      harness={to.harness.id}
      name={to.harness.name}
      className="handover-mark"
      decorative
    />
  );
}

function DestinationRow({
  destination,
  about,
}: {
  destination: Destination;
  about: string;
}) {
  const { to, kind, refused } = destination;
  const agent = kind === "agent" ? to.agent : undefined;
  const profile = useAgentProfile(agent ?? { id: "", name: "" });
  return (
    <>
      <Face destination={destination} />
      <span className="agent-recipient-text">
        <span className="handover-destination-name truncate">
          {agent
            ? [agent.name, profile.handle && `@${profile.handle}`]
                .filter(Boolean)
                .join(" · ")
            : to.harness.name}
        </span>
        <small>{refused ?? about}</small>
      </span>
    </>
  );
}

/** The two lists of one Chat, and what choosing from them does. */
function useDestinations(chatId: string, open: boolean) {
  const client = useChatClient();
  const choices = useHandoverChoices(chatId, open);
  // An Automation's Chat keeps the Agent and Harness it was set up with.
  const agents: Destination[] = choices?.from.agent
    ? choices.agents
        .filter((one) => one.blocker?.code !== "automation")
        .map((one) => ({
          to: one.to,
          kind: "agent",
          refused: one.blocker?.sentence,
        }))
    : [];
  const harnesses: Destination[] =
    choices?.harnesses
      .filter((one) => one.blocker?.code !== "automation")
      .map((one) => ({
        to: one.to,
        kind: "harness",
        refused: one.blocker?.sentence,
      })) ?? [];
  const options = useHarnessModels(
    [...agents, ...harnesses].map((one) => one.to.harness.id),
  );
  // A Harness row is already named after its Harness.
  const about = ({ to, kind }: Destination) =>
    [
      kind === "agent" && to.harness.name,
      modelName(options.get(to.harness.id), to.model),
    ]
      .filter(Boolean)
      .join(" · ");
  const pick = (destination: Destination) => {
    if (choices) pickHandover(client, chatId, destination.to, choices.from);
  };
  return { agents, harnesses, about, pick };
}

function Rows({
  destinations,
  about,
  onPick,
}: {
  destinations: Destination[];
  about: (destination: Destination) => string;
  onPick: (destination: Destination) => void;
}) {
  return destinations.map((destination) => (
    <DropdownMenuItem
      key={`${destination.to.agent?.id ?? ""}:${destination.to.harness.id}`}
      disabled={Boolean(destination.refused)}
      onSelect={() => onPick(destination)}
    >
      <DestinationRow destination={destination} about={about(destination)} />
    </DropdownMenuItem>
  ));
}

function keepDestinationOpen(event: PointerEvent<HTMLDivElement>) {
  const { currentTarget, pointerType, relatedTarget } = event;
  if (pointerType !== "mouse" || !(relatedTarget instanceof Node)) return;
  const submenuId = currentTarget.getAttribute("aria-controls");
  if (
    submenuId &&
    currentTarget.ownerDocument
      .getElementById(submenuId)
      ?.contains(relatedTarget)
  ) {
    // A direct move can reach the submenu while Radix still remembers a move
    // in the opposite direction on the opener. Its focus fallback would close
    // the destination menu the pointer is entering.
    event.preventDefault();
  }
}

export function HandOffMenu({
  both = false,
}: {
  /** The Chat's menu offers Switch Harness beside it. */
  both?: boolean;
}) {
  const around = useContext(HandoverChatContext);
  if (!around || around.held) return null;
  return <HandOffSubmenus both={both} chatId={around.chatId} />;
}

function HandOffSubmenus({ both, chatId }: { both: boolean; chatId: string }) {
  const { agents, harnesses, about, pick } = useDestinations(chatId, true);
  const handOff = "Hand off to Agent";
  const switchHarness = "Switch Harness";
  if (!agents.length && !(both && harnesses.length)) return null;
  return (
    <>
      {!both && <DropdownMenuSeparator />}
      {agents.length > 0 && (
        <DropdownMenuSub narrowBackLabel={handOff}>
          <DropdownMenuSubTrigger onPointerLeave={keepDestinationOpen}>
            <DesktopIcon name="ArrowRightLeft" />
            {handOff}
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent className="w-89 min-w-0">
            <Rows destinations={agents} about={about} onPick={pick} />
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      )}
      {both && harnesses.length > 0 && (
        <DropdownMenuSub narrowBackLabel={switchHarness}>
          <DropdownMenuSubTrigger onPointerLeave={keepDestinationOpen}>
            <DesktopIcon name="RefreshCw" />
            {switchHarness}
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent className="w-72 min-w-0">
            <Rows destinations={harnesses} about={about} onPick={pick} />
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      )}
      {both && <DropdownMenuSeparator />}
    </>
  );
}

/** On a card that says the Harness stopped: go on with another one. */
export function SwitchHarnessButton({
  chatId,
  size = "sm",
}: {
  chatId: string;
  size?: "sm" | "compact";
}) {
  const { harnesses, about, pick } = useDestinations(chatId, true);
  if (!harnesses.length) return null;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button type="button" variant="ghost" size={size}>
          Switch Harness
          <DesktopIcon name="ChevronDown" size={14} data-icon="inline-end" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" side="top" className="w-72 min-w-0">
        <Rows destinations={harnesses} about={about} onPick={pick} />
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** Both actions, in the Chat's own menu. */
export function HandOffRows({
  chatId,
  held,
}: {
  chatId: string;
  /** A handoff was sent already: it is changed on its own row. */
  held: boolean;
}) {
  // The Chat's header stands outside the Agents' profiles that its message box reads.
  const agents = useAgentRecords(true);
  return (
    <AgentChatContext value={{ agents }}>
      <HandoverChatContext value={{ chatId, held }}>
        <HandOffMenu both />
      </HandoverChatContext>
    </AgentChatContext>
  );
}
