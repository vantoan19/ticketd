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
import type { Project } from "@/lib/api/client";

const ignore = () => {};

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
  // A new version replaces what the form holds.
  const [proposal, setProposal] = useState<{
    version: number;
    profile: AgentChanges;
  }>({ version: 0, profile: {} });
  const [drafting, setDrafting] = useState(false);
  const [chatId, setChatId] = useState<string | null>(null);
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
    setProposal(({ version }) => ({ version: version + 1, profile }));
    setDrafting(false);
  };

  if (drafting)
    return (
      <DraftChat
        chatId={chatId}
        projects={projects}
        single={single}
        onStarted={setChatId}
        onReview={propose}
        onBack={() => setDrafting(false)}
      />
    );

  return (
    <ProfileForm
      key={proposal.version}
      agent={null}
      initial={proposal.profile}
      onSaved={onSaved}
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
