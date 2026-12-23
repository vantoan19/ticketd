import { useEffect, useState } from "react";
import { ArrowLeft } from "lucide-react";
import { Alert, AlertActions, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import {
  agentsClient,
  type AgentChanges,
  type AgentSaved,
  type AgentTemplate,
} from "@/features/agents/client";
import { ProfileForm } from "@/features/agents/ProfileForm";
import {
  describeJobRequest,
  proposedProfile,
} from "@/features/agents/proposed-profile";
import { ChatDetail } from "@/features/chats/ChatDetail";
import { NewChat } from "@/features/chats/NewChat";
import { useChat } from "@/features/chats/use-chats";
import { useKept } from "@/features/discussions/kept";
import type { Project } from "@/lib/api/client";

const ignore = () => {};

/** What an unfinished new Agent holds, until it is created or discarded. */
const EMPTY: {
  /** A new version replaces what the form holds. */
  version: number;
  profile: AgentChanges;
  chatId: string | null;
} = { version: 0, profile: {}, chatId: null };

/**
 * The starting points for a new Agent: by hand, from a template, or drafted in an
 * ordinary Chat from a description. All three end in the same editable profile,
 * and only its Create button saves anything.
 */
export function NewAgent({
  projects,
  single,
  onSaved,
  onBack,
}: {
  projects?: readonly Project[] | undefined;
  single: boolean;
  onSaved: (saved: AgentSaved) => void;
  onBack: () => void;
}) {
  const [templates, setTemplates] = useState<AgentTemplate[]>([]);
  const [held, hold] = useKept("agent:new", EMPTY);
  const [drafting, setDrafting] = useState(false);
  const { chatId } = held;
  useEffect(() => {
    let current = true;
    agentsClient.templates().then(
      (found) => current && setTemplates(found),
      // The profile can still be written by hand.
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, []);

  const propose = (profile: AgentChanges) => {
    hold({
      ...held,
      version: held.version + 1,
      profile: { ...held.profile, ...profile },
    });
    setDrafting(false);
  };
  const discard = () => hold({ ...EMPTY, version: held.version + 1 });
  const begun = chatId !== null || Object.keys(held.profile).length > 0;

  if (drafting)
    return (
      <DraftChat
        chatId={chatId}
        projects={projects}
        single={single}
        onStarted={(chatId) => hold({ ...held, chatId })}
        onReview={propose}
        onBack={() => setDrafting(false)}
      />
    );

  return (
    <ProfileForm
      key={held.version}
      agent={null}
      initial={held.profile}
      onEdit={(profile) => hold({ ...held, profile })}
      onSaved={(saved) => {
        discard();
        onSaved(saved);
      }}
      onBack={onBack}
      above={
        <div className="agent-starts" role="group" aria-label="Start from">
          <span className="agent-hint">Start from</span>
          {templates.map((template) => (
            <Button
              key={template.id}
              type="button"
              variant="outline"
              size="sm"
              onClick={() => propose(template.profile as AgentChanges)}
            >
              {template.profile.name}
            </Button>
          ))}
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => setDrafting(true)}
          >
            {chatId ? "Back to the Chat" : "Describe the job"}
          </Button>
          {begun && (
            <Button type="button" variant="ghost" size="sm" onClick={discard}>
              Discard
            </Button>
          )}
        </div>
      }
    />
  );
}

function DraftChat({
  chatId,
  projects,
  single,
  onStarted,
  onReview,
  onBack,
}: {
  chatId: string | null;
  projects?: readonly Project[] | undefined;
  single: boolean;
  onStarted: (chatId: string) => void;
  onReview: (profile: AgentChanges) => void;
  onBack: () => void;
}) {
  const pane = {
    expanded: false,
    single: false,
    onExpand: ignore,
    onReturn: ignore,
    onClose: onBack,
    crumb: (
      <div className="agent-home-head">
        {single && (
          <IconButton label="Back to the profile" onClick={onBack}>
            <ArrowLeft aria-hidden />
          </IconButton>
        )}
        <span className="agent-home-name">New Agent</span>
      </div>
    ),
  };
  if (!chatId)
    return (
      <NewChat
        {...pane}
        projects={projects}
        compose={{
          draftKey: "agent:new",
          heading: "What should this Agent do?",
          message: describeJobRequest,
        }}
        onCreated={onStarted}
      />
    );
  return <DraftedChat id={chatId} pane={pane} onReview={onReview} />;
}

function DraftedChat({
  id,
  pane,
  onReview,
}: {
  id: string;
  pane: Omit<Parameters<typeof ChatDetail>[0], "id" | "notice">;
  onReview: (profile: AgentChanges) => void;
}) {
  const { snapshot } = useChat(id);
  const draft = snapshot?.items.reduce<AgentChanges | null>(
    (found, item) =>
      item.kind === "response" && item.state === "complete"
        ? (proposedProfile(item.text) ?? found)
        : found,
    null,
  );
  return (
    <ChatDetail
      {...pane}
      id={id}
      focusRequest={false}
      {...(draft && {
        notice: (
          <Alert size="compact">
            <AlertDescription>
              A draft profile is ready. Nothing is saved yet.
            </AlertDescription>
            <AlertActions>
              <Button size="sm" onClick={() => onReview(draft)}>
                Review draft
              </Button>
            </AlertActions>
          </Alert>
        ),
      })}
    />
  );
}
