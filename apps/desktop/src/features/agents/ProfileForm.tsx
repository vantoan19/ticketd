import { useEffect, useId, useMemo, useState, type ReactNode } from "react";
import { RadioGroup } from "radix-ui";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Disclosure } from "@/components/ui/disclosure";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { AgentFace } from "@/features/agents/AgentFace";
import {
  agentsClient,
  type Agent,
  type AgentChanges,
  type AgentSaved,
} from "@/features/agents/client";
import { FACE_CHOICES, faceOf } from "@/features/agents/faces";
import type { Draft, ProfileDraft } from "@/features/agents/profile-draft";
import { agentChatsRead } from "@/features/agents/reads";
import { useChatClient, type HarnessOptions } from "@/features/chats/client";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { useChatList } from "@/features/chats/use-chats";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { plural } from "@/lib/format";
import { skip, useRead, useWrote } from "@/lib/workspace-reads";
import "@/features/agents/profile.css";

const DEFAULT_MODEL = "default";

export function Field({
  label,
  hint,
  error,
  children,
}: {
  label: string;
  hint?: string | undefined;
  error?: string | undefined;
  children: (id: string, noteId: string | undefined) => ReactNode;
}) {
  const id = useId();
  const note = error ?? hint;
  const noteId = note ? `${id}-note` : undefined;
  return (
    <div className="agent-profile-field">
      <Label htmlFor={id}>{label}</Label>
      {children(id, noteId)}
      {note && (
        <p
          id={noteId}
          className="agent-hint"
          data-tone={error ? "error" : undefined}
        >
          {note}
        </p>
      )}
    </div>
  );
}

/** The drawn faces. A saved emoji stays until another face is picked. */
function AvatarChoices({
  id,
  avatar,
  preview,
  onPick,
}: {
  id: string;
  avatar: string;
  preview: boolean;
  onPick: (avatar: string) => void;
}) {
  const labelId = useId();
  return (
    <div className="agent-avatar-row">
      {preview && <AgentFace agent={{ id, avatar }} size={48} />}
      <span id={labelId}>Avatar</span>
      <RadioGroup.Root
        className="agent-avatars"
        aria-labelledby={labelId}
        orientation="horizontal"
        value={faceOf({ id, avatar }) ?? ""}
        onValueChange={onPick}
      >
        {FACE_CHOICES.map(({ key, label }) => (
          <RadioGroup.Item
            key={key}
            value={key}
            aria-label={label}
            title={label}
            className="agent-avatar-choice"
          >
            <AgentFace agent={{ id, avatar: key }} size={28} />
          </RadioGroup.Item>
        ))}
      </RadioGroup.Root>
    </div>
  );
}

/** Which other Agents this one may ask a question while it answers. */
function Advisers({
  name,
  others,
  chosen,
  onChange,
}: {
  name: string;
  others: readonly Agent[];
  chosen: string[];
  onChange: (advisers: string[]) => void;
}) {
  const note = "keeps its own permissions and can make changes.";
  const only = others.length === 1 ? others[0] : undefined;
  return (
    <fieldset className="agent-advisers">
      <legend>Other Agents</legend>
      {others.map((agent) => (
        <label key={agent.id}>
          <AgentFace agent={agent} size={28} />
          <span>
            Let {name} ask for advice from @{agent.handle}
            {(only || chosen.includes(agent.id)) && (
              <small>
                {`${agent.name} ${note} Only the lead Agent can ask for advice.`}
              </small>
            )}
          </span>
          <input
            type="checkbox"
            checked={chosen.includes(agent.id)}
            onChange={(event) =>
              onChange(
                event.target.checked
                  ? [...chosen, agent.id]
                  : chosen.filter((id) => id !== agent.id),
              )
            }
          />
        </label>
      ))}
      {!only && !others.some((agent) => chosen.includes(agent.id)) && (
        <p className="agent-hint">
          An Agent you ask {note} Only the lead Agent can ask for advice.
        </p>
      )}
    </fieldset>
  );
}

function RunsWith({
  draft,
  onChange,
}: {
  draft: Draft;
  onChange: (edit: Partial<Draft>) => void;
}) {
  const catalog = useHarnessCatalog();
  const client = useChatClient();
  const [options, setOptions] = useState<HarnessOptions | null>(null);
  useEffect(() => {
    let current = true;
    client.harnessOptions(draft.harness).then(
      (found) => current && setOptions(found),
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [client, draft.harness]);
  const models =
    options?.harness_id === draft.harness ? options.models : undefined;
  return (
    <div className="agent-pair">
      <Field label="Runs with">
        {(field) => (
          <Select
            value={draft.harness}
            onValueChange={(harness) => onChange({ harness, model: null })}
          >
            <SelectTrigger id={field}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {catalog.map((entry) => (
                <SelectItem key={entry.id} value={entry.id}>
                  {entry.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </Field>
      <Field label="Model">
        {(field) => (
          <Select
            value={draft.model ?? DEFAULT_MODEL}
            onValueChange={(model) =>
              onChange({ model: model === DEFAULT_MODEL ? null : model })
            }
          >
            <SelectTrigger id={field}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={DEFAULT_MODEL}>Default</SelectItem>
              {draft.model &&
                !models?.some((model) => model.id === draft.model) && (
                  <SelectItem value={draft.model}>{draft.model}</SelectItem>
                )}
              {models
                ?.filter((model) => model.id !== DEFAULT_MODEL)
                .map((model) => (
                  <SelectItem key={model.id} value={model.id}>
                    {model.label}
                  </SelectItem>
                ))}
            </SelectContent>
          </Select>
        )}
      </Field>
    </div>
  );
}

/** What is true today of what an Agent may reach. None of it is saved here. */
function Reach({ harness }: { harness: string }) {
  const catalog = useHarnessCatalog();
  const name = catalog.find((entry) => entry.id === harness)?.name ?? harness;
  return (
    <div className="agent-rules">
      <p className="agent-rule">
        <DesktopIcon name="ShieldCheck" />
        <span>Permissions</span>
        <small>{name} settings</small>
      </p>
      <div className="agent-rule-more">
        <Disclosure
          iconSize={14}
          label={
            <span className="agent-rule-label">
              <DesktopIcon name="BookOpen" />
              <span>Workspace and skills</span>
              <small>All of ticketd</small>
            </span>
          }
        >
          <p className="agent-hint">
            This Agent can find anything you can open in this ticketd workspace.
            Only skills enabled in {name} and the Project are available. Files
            and connected apps keep their existing permissions.
          </p>
        </Disclosure>
      </div>
    </div>
  );
}

const slug = (name: string) => name.trim().toLowerCase().replace(/\s+/g, "-");

/**
 * An Agent's settings: who it is and what it is told, what it runs with, or all
 * of it for a new one.
 */
export function ProfileForm({
  agent,
  agents,
  form,
  section,
  onSaved,
  onCancel,
  onEdit,
}: {
  /** null creates one. */
  agent: Agent | null;
  agents: readonly Agent[];
  form: ProfileDraft;
  section: "profile" | "access" | "new";
  onSaved?: ((saved: AgentSaved) => void) | undefined;
  onCancel: () => void;
  /** Told what differs from the saved profile after each edit. */
  onEdit?: ((changes: AgentChanges) => void) | undefined;
}) {
  const wrote = useWrote();
  const apps = useHarnessCatalog();
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [automations, setAutomations] = useState<string[]>([]);
  const [kept, setKept] = useState<string | null>(null);
  const id = agent?.id;
  useEffect(() => {
    if (!id) return;
    let current = true;
    agentsClient.automations(id).then(
      (names) => current && setAutomations(names),
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [id]);

  // An edit reaches the Agent's Chats from their next Turn.
  const agentChats = useRead(agentChatsRead, id ? null : skip).value;
  const active = useChatList("active", Boolean(id))?.chats;
  const openChats = useMemo(() => {
    const mine = new Set(
      agentChats
        ?.filter((entry) => entry.agent_id === id)
        .flatMap((entry) => entry.chat_ids),
    );
    return active?.filter((chat) => mine.has(chat.id)).length ?? 0;
  }, [agentChats, active, id]);

  const { draft, changes, dirty } = form;
  const [drafted] = useState(() => Boolean(draft.preferences));
  const set = (edit: Partial<Draft>) => {
    const next = form.set(edit);
    onEdit?.(next);
  };
  const others = agents.filter((other) => other.id !== id);
  const handle = draft.handle.trim().toLowerCase();
  const handleError = /[\s@]/.test(draft.handle)
    ? "Remove spaces and @."
    : handle &&
        others.some((other) => other.handle.toLowerCase() === handle) &&
        "handle" in changes
      ? "That handle is taken."
      : undefined;
  // These reach the Automations too; the rest is the person's own.
  const shared =
    "name" in changes || "instructions" in changes || "runs_with" in changes;
  const blocked = !draft.name.trim() || Boolean(handleError) || saving;
  const chatApp =
    apps.find((entry) => entry.id === draft.harness)?.name ?? draft.harness;
  const [unchanged, setUnchanged] = useState(false);

  const reached = [
    automations.length === 1
      ? automations[0]
      : automations.length > 1 && plural(automations.length, "Automation"),
    openChats > 0 && plural(openChats, "open Chat"),
  ].filter(Boolean);

  const impact = automations.length > 0 && (
    <p className="agent-impact">
      <DesktopIcon name="Workflow" />
      <span>
        Also used by <b>{automations.join(", ")}</b>. Changes apply to future
        runs.
      </span>
    </p>
  );

  const save = () => {
    setSaving(true);
    setFailure(null);
    const sent = agent
      ? agentsClient.update(agent.id, changes)
      : agentsClient.create({
          ...changes,
          name: draft.name,
          runs_with: { harness: draft.harness, model: draft.model },
        });
    sent.then(
      (result) => {
        setSaving(false);
        void wrote();
        form.done(result.agent);
        setKept(result.automations.length ? result.unattended_kept : null);
        onSaved?.(result);
      },
      (error: unknown) => {
        setSaving(false);
        setFailure(describeFailure(error, "save the profile"));
      },
    );
  };

  return (
    <form
      className="agent-profile-form"
      data-section={section}
      data-dirty={dirty || undefined}
      onSubmit={(event) => {
        event.preventDefault();
        if (blocked) return;
        if (section === "new" || dirty) save();
        else setUnchanged(true);
      }}
    >
      {failure && <FailureAlert size="compact" failure={failure} />}
      {agent?.handle_ambiguous && (
        <Alert tone="attention" size="compact">
          <AlertDescription>
            Another Agent also uses @{agent.handle}. Change one of them.
          </AlertDescription>
        </Alert>
      )}
      {section !== "access" && (
        <>
          <AvatarChoices
            id={id ?? ""}
            avatar={draft.avatar}
            preview={section === "new"}
            onPick={(avatar) => set({ avatar })}
          />
          <div className="agent-pair">
            <Field label="Name">
              {(field) => (
                <Input
                  id={field}
                  value={draft.name}
                  onChange={(event) => set({ name: event.target.value })}
                />
              )}
            </Field>
            <Field
              label="Unique handle"
              hint="Leave out the @."
              error={handleError}
            >
              {(field, noteId) => (
                <Input
                  id={field}
                  value={draft.handle}
                  placeholder={agent ? undefined : slug(draft.name)}
                  aria-describedby={noteId}
                  aria-invalid={handleError ? true : undefined}
                  onChange={(event) => set({ handle: event.target.value })}
                />
              )}
            </Field>
          </div>
          <Field label="Short description">
            {(field) => (
              <Input
                id={field}
                value={draft.description}
                onChange={(event) => set({ description: event.target.value })}
              />
            )}
          </Field>
          <Field label="Instructions">
            {(field) => (
              <div className="agent-instructions">
                <Textarea
                  id={field}
                  value={draft.instructions}
                  onChange={(event) =>
                    set({ instructions: event.target.value })
                  }
                />
              </div>
            )}
          </Field>
          {/* A saved Agent's are behind its More menu. They show here when
              a drafted or restored version brings some, so none is saved
              unseen. */}
          {(section === "new" ? drafted : "preferences" in changes) && (
            <Field
              label="Preferences"
              hint="For your own Chats. Automations don’t see these."
            >
              {(field, noteId) => (
                <Textarea
                  id={field}
                  aria-describedby={noteId}
                  value={draft.preferences}
                  onChange={(event) => set({ preferences: event.target.value })}
                />
              )}
            </Field>
          )}
          {section === "profile" && !dirty && impact}
        </>
      )}
      {section !== "profile" && <RunsWith draft={draft} onChange={set} />}
      {section === "access" && (
        <>
          <Reach harness={draft.harness} />
          {others.length > 0 && (
            <Advisers
              name={draft.name}
              others={others}
              chosen={draft.advisers}
              onChange={(advisers) => set({ advisers })}
            />
          )}
          {impact}
        </>
      )}
      {section === "new" && (
        <p className="agent-hint">
          Can look up records you can read in this workspace. New Chats use{" "}
          {chatApp} settings.
        </p>
      )}
      {kept && (
        <Alert tone="attention" size="compact">
          <AlertDescription>
            Automations keep the Chat app they had. {kept}
          </AlertDescription>
        </Alert>
      )}
      <div className="agent-form-end">
        <Button type="submit" size="control" disabled={blocked}>
          Save profile
        </Button>
        <Button
          type="button"
          variant="ghost-foreground"
          size="control"
          onClick={onCancel}
        >
          Cancel
        </Button>
        {unchanged && !dirty && (
          <p className="agent-save-note" role="status">
            No changes to save
          </p>
        )}
        {section === "profile" && dirty && (
          <p className="agent-save-note" role="status">
            Unsaved changes
            {shared &&
              reached.length > 0 &&
              ` · Applies to ${reached.join(" and ")}`}
          </p>
        )}
      </div>
    </form>
  );
}
