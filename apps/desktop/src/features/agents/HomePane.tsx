import { useCallback, useEffect, useState } from "react";
import {
  ArrowLeft,
  Brain,
  History,
  SlidersHorizontal,
  SquarePen,
} from "@/lib/icons";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { AgentFace } from "@/features/agents/AgentFace";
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
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { NewChat } from "@/features/chats/NewChat";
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

  if (failure) return <FailureState failure={failure} onRetry={load} />;
  if (!home) return null;

  const head = (
    <div className="agent-home-head">
      <IconButton label="Back to Agents" onClick={onBack}>
        <ArrowLeft aria-hidden />
      </IconButton>
      <AgentFace agent={agent} size={20} />
      <span className="agent-home-name">{agent.name}</span>
      <IconButton label={`${agent.name} profile`} onClick={onProfile}>
        <SlidersHorizontal aria-hidden />
      </IconButton>
      <Remember agentId={agent.id} projects={projects} />
      {home.chat_id && (
        <IconButton
          label="New Home Chat"
          onClick={() => setOver({ kind: "review" })}
        >
          <SquarePen aria-hidden />
        </IconButton>
      )}
      {home.earlier_chat_ids.length > 0 && (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <IconButton label="Earlier Home Chats">
              <History aria-hidden />
            </IconButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start">
            {home.earlier_chat_ids.map((chatId, index) => (
              <DropdownMenuItem
                key={chatId}
                onSelect={() => setOver({ kind: "earlier", chatId })}
              >
                {index === 0
                  ? "Previous Home Chat"
                  : `Home Chat ${home.earlier_chat_ids.length - index}`}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      )}
    </div>
  );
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
        crumb={head}
        notice={
          <>
            An earlier Home Chat.{" "}
            <Button variant="link" size="sm" onClick={() => setOver(null)}>
              Back to Home
            </Button>
          </>
        }
      />
    );

  if (over?.kind === "review")
    return (
      <section className="ticket-detail chat-pane" aria-label="New Home Chat">
        <div className="detail-header">{head}</div>
        <div className="agent-form">
          <div className="agent-column">
            <h2>Start a new Home Chat?</h2>
            <p>
              It runs with {harnessName(agent.runs_with.harness)} and carries
              {agent.name}’s instructions and preferences. This conversation
              stays behind, readable under Earlier Home Chats.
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
        resting={false}
        crumb={head}
        home={{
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
      crumb={head}
      focusRequest={false}
      notice={
        <>
          {moved && (
            <span>
              {agent.name} now runs with {harnessName(agent.runs_with.harness)}.
              This Chat stays with {harnessName(home.chat_harness ?? "")}.{" "}
              <Button
                variant="link"
                size="sm"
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
        </>
      }
    />
  );
}

/** The person's own "remember this", saved at once. */
function Remember({
  agentId,
  projects,
}: {
  agentId: string;
  projects?: readonly Project[] | undefined;
}) {
  const [open, setOpen] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <IconButton label="Remember something" title="Remember something">
          <Brain aria-hidden />
        </IconButton>
      </PopoverTrigger>
      <PopoverContent align="start">
        {failure && <FailureAlert size="compact" failure={failure} />}
        <MemoryForm
          projects={projects}
          onCancel={() => setOpen(false)}
          onSave={(text, scope) =>
            void memoryClient.save(agentId, { text, scope, source: null }).then(
              () => {
                setFailure(null);
                setOpen(false);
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
