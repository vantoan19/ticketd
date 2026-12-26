import { Tooltip } from "@/components/ui/tooltip";
import { useCallback, useEffect, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
} from "@/components/ui/popover";
import { AgentFace } from "@/features/agents/AgentFace";
import { AgentSwitch } from "@/features/agents/AgentPage";
import { agentsRead } from "@/features/agents/reads";
import { useRead } from "@/lib/workspace-reads";
import {
  agentsClient,
  type Agent,
  type AgentHome,
} from "@/features/agents/client";
import { memoryClient } from "@/features/agents/memory";
import type { OpenAgents } from "@/features/agents/route";
import { MemoryForm } from "@/features/agents/MemoryForm";
import { HomeSuggestions } from "@/features/agents/MemoryList";
import { ChatDetail } from "@/features/chats/ChatDetail";
import { useChatClient } from "@/features/chats/client";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { NewChat } from "@/features/chats/NewChat";
import { useChatAgents } from "@/features/chats/use-chat-agents";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useOnWorkspaceChange } from "@/lib/workspace-change";
import type { Project } from "@/lib/api/client";

/** What the pane shows over the Home Chat, when the person asked for something else. */
type Over =
  | { kind: "review" }
  | { kind: "successor" }
  | { kind: "earlier"; chatId: string };

const ignore = () => {};

/** What other Agents asked in this Home Chat offered to remember. */
function GuestSuggestions({
  chatId,
  homeId,
  projects,
}: {
  chatId: string;
  homeId: string;
  projects?: readonly Project[] | undefined;
}) {
  const inputs = useChatAgents(useChatClient(), chatId, "")?.inputs ?? [];
  const guests = new Map(
    inputs.map((input) => [input.agent_id, input.agent_name]),
  );
  guests.delete(homeId);
  return [...guests].map(([id, name]) => (
    <HomeSuggestions key={id} agentId={id} name={name} projects={projects} />
  ));
}

/**
 * One Agent's Home: its ongoing Chat, New Chat until the first message starts
 * one, and the way to a successor or an earlier one.
 */
export function HomePane({
  agent,
  projects,
  go,
}: {
  agent: Agent;
  projects?: readonly Project[] | undefined;
  go: OpenAgents;
}) {
  const onBack = () => go({ page: "directory" });
  const onProfile = () => go({ page: "overview", agentId: agent.id });
  const [home, setHome] = useState<AgentHome | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [over, setOver] = useState<Over | null>(null);
  const catalog = useHarnessCatalog();
  const { value: agents } = useRead(agentsRead, null);
  const harnessName = (id: string) =>
    catalog.find((entry) => entry.id === id)?.name ?? id;

  const load = useCallback(() => {
    agentsClient.home(agent.id).then(
      (found) => {
        setFailure(null);
        setHome(found);
      },
      (error: unknown) =>
        setFailure(describeFailure(error, "open the Home Chat")),
    );
  }, [agent.id]);
  useEffect(load, [load]);
  useOnWorkspaceChange(load);

  if (!home)
    return failure ? <FailureState failure={failure} onRetry={load} /> : null;

  const head = (
    <IconButton label="Back to Agents" onClick={onBack}>
      <DesktopIcon name="ArrowLeft" />
    </IconButton>
  );
  const heading = (
    <div className="agent-home-head">
      <h2 id="chat-heading" className="sr-only">
        {agent.name}
      </h2>
      <AgentSwitch
        label={
          <span className="agent-home-head">
            <AgentFace agent={agent} size={20} />
            <Tooltip content={agent.name} overflowOnly>
              <span className="agent-home-name">{agent.name}</span>
            </Tooltip>
            <span className="agent-handle">@{agent.handle}</span>
          </span>
        }
        agents={agents ?? [agent]}
        current={agent}
        onSwitch={(other) => go({ page: "home", agentId: other.id })}
        onNew={() => go({ page: "new" })}
      />
    </div>
  );
  const actions = (
    <>
      <IconButton
        label="View Agent profile"
        variant="ghost"
        size="icon-control"
        onClick={onProfile}
      >
        <DesktopIcon name="SlidersHorizontal" />
      </IconButton>
      <HomeMenu
        agentId={agent.id}
        projects={projects}
        earlier={home.earlier_chat_ids}
        onNew={home.chat_id ? () => setOver({ kind: "review" }) : undefined}
        onEarlier={(chatId) => setOver({ kind: "earlier", chatId })}
      />
    </>
  );
  const chrome = {
    crumb: head,
    heading,
    headerActions: actions,
    homeAgentId: agent.id,
  };
  const pane = {
    expanded: false,
    single: false,
    onExpand: ignore,
    onReturn: ignore,
    onClose: onBack,
  };

  if (over?.kind === "earlier")
    return (
      <ChatDetail
        key={over.chatId}
        id={over.chatId}
        {...pane}
        {...chrome}
        notice={
          <>
            An earlier Home Chat.{" "}
            <Button variant="link" size="control" onClick={() => setOver(null)}>
              Back to Home
            </Button>
          </>
        }
      />
    );

  if (over?.kind === "review")
    return (
      <section className="ticket-detail chat-pane" aria-label="New Home Chat">
        <div className="detail-header">
          <div className="detail-title-group">
            {head}
            {heading}
          </div>
          <div className="detail-actions">{actions}</div>
        </div>
        <div className="agent-scroll">
          <div className="agent-home-review">
            <h2>Start a new Home Chat?</h2>
            <p>
              It runs with {harnessName(agent.runs_with.harness)} and carries
              the instructions and preferences of {agent.name}. This
              conversation stays behind, readable under Earlier Home Chats.
            </p>
            {agent.instructions && (
              <pre className="agent-carried">{agent.instructions}</pre>
            )}
            {agent.preferences && (
              <pre className="agent-carried">{agent.preferences}</pre>
            )}
            <div className="agent-home-actions">
              <Button variant="outline" onClick={() => setOver(null)}>
                Cancel
              </Button>
              <Button onClick={() => setOver({ kind: "successor" })}>
                Continue
              </Button>
            </div>
          </div>
        </div>
      </section>
    );

  if (!home.chat_id || over?.kind === "successor")
    return (
      <NewChat
        key={`${agent.id}:${home.chat_id ?? ""}`}
        projects={projects}
        {...pane}
        resting
        crumb={head}
        home={{
          heading,
          actions,
          handle: agent.handle,
          avatar: agent.avatar,
          description: agent.description,
          agentId: agent.id,
          name: agent.name,
          replaces: home.chat_id,
          harness: agent.runs_with.harness,
          model: agent.runs_with.model,
        }}
        onCreated={() => {
          setOver(null);
          load();
        }}
      />
    );

  const moved =
    home.chat_harness !== null && home.chat_harness !== agent.runs_with.harness;
  return (
    <ChatDetail
      key={home.chat_id}
      id={home.chat_id}
      {...pane}
      {...chrome}
      focusRequest={false}
      notice={
        <>
          {failure && (
            <FailureAlert size="compact" failure={failure} onRetry={load} />
          )}
          {moved && (
            <span>
              {agent.name} now runs with {harnessName(agent.runs_with.harness)}.
              This Chat stays with {harnessName(home.chat_harness ?? "")}.{" "}
              <Button
                variant="link"
                size="control"
                onClick={() => setOver({ kind: "review" })}
              >
                Start a new Home Chat
              </Button>
            </span>
          )}
          <HomeSuggestions
            agentId={agent.id}
            name={agent.name}
            projects={projects}
          />
          <GuestSuggestions
            chatId={home.chat_id}
            homeId={agent.id}
            projects={projects}
          />
        </>
      }
    />
  );
}

/** What the design's header leaves out: successors, earlier Chats, memory. */
function HomeMenu({
  agentId,
  projects,
  earlier,
  onNew,
  onEarlier,
}: {
  agentId: string;
  projects?: readonly Project[] | undefined;
  earlier: readonly string[];
  onNew: (() => void) | undefined;
  onEarlier: (chatId: string) => void;
}) {
  const [remembering, setRemembering] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  return (
    <Popover open={remembering} onOpenChange={setRemembering}>
      <DropdownMenu>
        <PopoverAnchor asChild>
          <DropdownMenuTrigger asChild>
            <IconButton
              label="Home Chat history and memory"
              variant="ghost"
              size="icon-control"
            >
              <DesktopIcon name="History" />
            </IconButton>
          </DropdownMenuTrigger>
        </PopoverAnchor>
        <DropdownMenuContent align="end">
          {onNew && (
            <DropdownMenuItem onSelect={onNew}>New Home Chat</DropdownMenuItem>
          )}
          <DropdownMenuItem onSelect={() => setRemembering(true)}>
            Remember something
          </DropdownMenuItem>
          {earlier.length > 0 && (
            <>
              <DropdownMenuSeparator />
              <DropdownMenuLabel>Earlier Home Chats</DropdownMenuLabel>
              {earlier.map((chatId, index) => (
                <DropdownMenuItem
                  key={chatId}
                  onSelect={() => onEarlier(chatId)}
                >
                  {index === 0
                    ? "Previous Home Chat"
                    : `Home Chat ${earlier.length - index}`}
                </DropdownMenuItem>
              ))}
            </>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
      <PopoverContent
        align="end"
        // The menu gives focus back to its trigger; the form takes it after.
        onFocusOutside={(event) => event.preventDefault()}
      >
        {failure && <FailureAlert size="compact" failure={failure} />}
        <MemoryForm
          projects={projects}
          onCancel={() => setRemembering(false)}
          onSave={(text, scope) =>
            memoryClient.save(agentId, { text, scope, source: null }).then(
              () => {
                setFailure(null);
                setRemembering(false);
              },
              (error: unknown) =>
                setFailure(describeFailure(error, "save the memory")),
            )
          }
        />
      </PopoverContent>
    </Popover>
  );
}
