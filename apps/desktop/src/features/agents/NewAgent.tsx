import { useEffect, useState } from "react";
import { RadioGroup } from "radix-ui";
import { Alert, AlertActions, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Label } from "@/components/ui/label";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Textarea } from "@/components/ui/textarea";
import { AgentFace } from "@/features/agents/AgentFace";
import { AgentPage } from "@/features/agents/AgentPage";
import {
  agentsClient,
  type Agent,
  type AgentChanges,
  type AgentTemplate,
} from "@/features/agents/client";
import { useProfileDraft } from "@/features/agents/profile-draft";
import { ProfileForm } from "@/features/agents/ProfileForm";
import {
  describeJobRequest,
  proposedProfile,
} from "@/features/agents/proposed-profile";
import { agentsRead, proposalsRead } from "@/features/agents/reads";
import type { OpenAgents } from "@/features/agents/route";
import { Suggestions } from "@/features/agents/Suggestions";
import { ChatDetail } from "@/features/chats/ChatDetail";
import { useChatClient } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { NewChat } from "@/features/chats/NewChat";
import { useChat } from "@/features/chats/use-chats";
import { useKept } from "@/features/discussions/kept";
import type { Project } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useRead, useWrote } from "@/lib/workspace-reads";
import "@/features/agents/profile.css";

const ignore = () => {};
const DRAFT_KEY = "agent:new";

type Way = "describe" | "template" | "manual";

/** What an unfinished new Agent holds, until it is created or discarded. */
const EMPTY: {
  /** A new version replaces what the form holds. */
  version: number;
  profile: AgentChanges;
  chatId: string | null;
  way: Way;
  job: string;
  templateId: string | null;
  /** What the profile was started from; choosing it again keeps the edits. */
  from: string | null;
  reviewing: boolean;
} = {
  version: 0,
  profile: {},
  chatId: null,
  way: "describe",
  job: "",
  templateId: null,
  from: null,
  reviewing: false,
};
type Held = typeof EMPTY;

/**
 * The starting points for a new Agent: drafted in an ordinary Chat from a
 * description, from a template, or by hand. All three end in the same editable
 * profile, and only its Save button saves anything.
 */
export function NewAgent({
  projects,
  go,
  onPlanningAgent,
}: {
  projects?: readonly Project[] | undefined;
  go: OpenAgents;
  onPlanningAgent?: ((agent: Agent) => Promise<void>) | undefined;
}) {
  const client = useChatClient();
  const [templates, setTemplates] = useState<AgentTemplate[]>([]);
  const [unread, setUnread] = useState<FailureDescription>();
  const [held, hold] = useKept(DRAFT_KEY, EMPTY);
  const [drafting, setDrafting] = useState(false);
  const [selection, setSelection] = useState<{
    agent: Agent;
    failure: FailureDescription;
  }>();
  useEffect(() => {
    let current = true;
    agentsClient.templates().then(
      (found) => current && setTemplates(found),
      // The profile can still be written by hand.
      (error: unknown) =>
        current && setUnread(describeFailure(error, "read the templates")),
    );
    return () => {
      current = false;
    };
  }, []);

  const discard = () => hold({ ...EMPTY, version: held.version + 1 });
  const review = (from: string, profile: AgentChanges) =>
    hold({
      ...held,
      reviewing: true,
      from,
      ...(held.from !== from && { profile, version: held.version + 1 }),
    });

  async function choosePlanningAgent(agent: Agent) {
    try {
      await onPlanningAgent?.(agent);
    } catch (reason) {
      setSelection({
        agent,
        failure: describeFailure(reason, "select the planning Agent"),
      });
    }
  }

  if (drafting)
    return (
      <DraftChat
        chatId={held.chatId}
        projects={projects}
        onStarted={(chatId) => hold({ ...held, chatId })}
        onReview={(profile) => {
          hold({
            ...held,
            reviewing: true,
            from: "draft",
            version: held.version + 1,
            profile: { ...held.profile, ...profile },
          });
          setDrafting(false);
        }}
        onBack={() => setDrafting(false)}
      />
    );

  return (
    <AgentPage
      label="New Agent"
      back={{ label: "Agents", onClick: () => go({ page: "directory" }) }}
      title={<strong>New Agent</strong>}
    >
      {selection && (
        <FailureAlert
          failure={selection.failure}
          actions={
            <Button
              size="sm"
              variant="outline"
              onClick={() => void choosePlanningAgent(selection.agent)}
            >
              Retry
            </Button>
          }
        />
      )}
      {held.reviewing ? (
        <ReviewProfile
          key={held.version}
          initial={held.profile}
          onEdit={(profile) => hold({ ...held, profile })}
          onBack={() => hold({ ...held, reviewing: false })}
          onCancel={discard}
          onSaved={(agent) => {
            discard();
            if (onPlanningAgent) void choosePlanningAgent(agent);
            else go({ page: "overview", agentId: agent.id });
          }}
        />
      ) : (
        <Start
          held={held}
          templates={templates}
          unread={unread}
          hold={hold}
          onDraft={() => {
            const draft = draftOf(client, DRAFT_KEY);
            // What was typed over it in the Chat stays.
            if (!held.chatId && draft.canPrefill())
              draft.setText(held.job.trim(), [], true);
            setDrafting(true);
          }}
          onReview={review}
          onDiscard={discard}
        />
      )}
    </AgentPage>
  );
}

function Start({
  held,
  templates,
  unread,
  hold,
  onDraft,
  onReview,
  onDiscard,
}: {
  held: Held;
  templates: AgentTemplate[];
  unread: FailureDescription | undefined;
  hold: (next: Held) => void;
  onDraft: () => void;
  onReview: (from: string, profile: AgentChanges) => void;
  onDiscard: () => void;
}) {
  const catalog = useHarnessCatalog();
  const wrote = useWrote();
  const proposals = useRead(proposalsRead, null);
  const suggested = (proposals.value ?? []).filter(
    ({ change }) => change.kind === "agent" && !change.agent_id,
  );
  const { way } = held;
  const template =
    templates.find((item) => item.id === held.templateId) ?? templates[0];
  const begun =
    held.chatId !== null ||
    held.job.trim() !== "" ||
    Object.keys(held.profile).length > 0;
  return (
    <div className="agent-creator">
      <div className="agent-new-faces">
        {["fox", "owl", "whale"].map((avatar) => (
          <AgentFace key={avatar} agent={{ id: avatar, avatar }} size={64} />
        ))}
      </div>
      <h1>New Agent</h1>
      <p className="agent-summary">
        Give your Agent a job and a name. You can edit both later.
      </p>
      <SegmentedControl<Way>
        aria-label="Start from"
        className="auto-cols-max"
        value={way}
        onValueChange={(next) => hold({ ...held, way: next })}
        options={[
          { value: "describe", label: "Describe" },
          { value: "template", label: "Template" },
          { value: "manual", label: "Manual" },
        ]}
      />
      {way === "describe" && (
        <div className="agent-profile-field">
          <Label htmlFor="agent-job">What should your Agent do?</Label>
          <Textarea
            id="agent-job"
            placeholder="Review release notes and flag missing steps…"
            value={held.job}
            onChange={(event) => hold({ ...held, job: event.target.value })}
          />
        </div>
      )}
      {way === "template" && unread && (
        <FailureAlert size="compact" failure={unread} />
      )}
      {way === "template" && (
        <RadioGroup.Root
          className="agent-templates"
          aria-label="Template"
          value={template?.id ?? ""}
          onValueChange={(templateId) => hold({ ...held, templateId })}
        >
          {templates.map(({ id, profile }) => (
            <RadioGroup.Item key={id} value={id} className="agent-template">
              <AgentFace
                agent={{ id, avatar: profile.avatar ?? "" }}
                size={48}
              />
              <span>
                <strong>{profile.name}</strong>
                <small>{profile.description}</small>
              </span>
              <DesktopIcon
                name={id === template?.id ? "CircleCheck" : "Circle"}
              />
            </RadioGroup.Item>
          ))}
        </RadioGroup.Root>
      )}
      {way === "manual" && (
        <p className="agent-hint agent-blank">
          Start with a blank profile and write your own instructions.
        </p>
      )}
      <div className="agent-creator-end">
        <small>Only you can use this Agent.</small>
        {begun && (
          <Button variant="ghost-foreground" size="control" onClick={onDiscard}>
            Discard
          </Button>
        )}
        {way === "describe" ? (
          <>
            {held.from === "draft" && (
              <Button
                variant="ghost"
                size="control"
                onClick={() => onReview("draft", held.profile)}
              >
                Review profile
              </Button>
            )}
            <Button
              size="control"
              disabled={!held.chatId && !held.job.trim()}
              onClick={onDraft}
            >
              {held.chatId ? "Back to the Chat" : "Draft in Chat"}
              <DesktopIcon name="ArrowRight" data-icon="inline-end" />
            </Button>
          </>
        ) : (
          <Button
            size="control"
            disabled={way === "template" && !template}
            onClick={() =>
              way === "manual"
                ? onReview("manual", {})
                : template &&
                  onReview(
                    `template:${template.id}`,
                    template.profile as AgentChanges,
                  )
            }
          >
            Review profile
            <DesktopIcon name="ArrowRight" data-icon="inline-end" />
          </Button>
        )}
      </div>
      {suggested.length > 0 && (
        <section className="agent-loose" aria-label="Suggested Agents">
          <h2>Suggested</h2>
          <Suggestions
            proposals={suggested}
            names={{
              agent: (id) => id,
              harness: (id) =>
                catalog.find((entry) => entry.id === id)?.name ?? id,
            }}
            onDecided={() => void wrote()}
            empty={false}
          />
        </section>
      )}
    </div>
  );
}

function ReviewProfile({
  initial,
  onEdit,
  onBack,
  onCancel,
  onSaved,
}: {
  initial: AgentChanges;
  onEdit: (profile: AgentChanges) => void;
  onBack: () => void;
  onCancel: () => void;
  onSaved: (agent: Agent) => void;
}) {
  const form = useProfileDraft(null, initial);
  const { value: agents } = useRead(agentsRead, null);
  return (
    <>
      <header className="agent-review-head">
        <h1>Review profile</h1>
        <Button variant="ghost-foreground" size="control" onClick={onBack}>
          <DesktopIcon name="ArrowLeft" data-icon="inline-start" />
          Back
        </Button>
      </header>
      <ProfileForm
        agent={null}
        agents={agents ?? []}
        form={form}
        section="new"
        onEdit={onEdit}
        onCancel={onCancel}
        onSaved={(saved) => onSaved(saved.agent)}
      />
    </>
  );
}

function DraftChat({
  chatId,
  projects,
  onStarted,
  onReview,
  onBack,
}: {
  chatId: string | null;
  projects?: readonly Project[] | undefined;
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
        <IconButton label="Back to the profile" onClick={onBack}>
          <DesktopIcon name="ArrowLeft" />
        </IconButton>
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
          draftKey: DRAFT_KEY,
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
              <Button size="control" onClick={() => onReview(draft)}>
                Review draft
              </Button>
            </AlertActions>
          </Alert>
        ),
      })}
    />
  );
}
