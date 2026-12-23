import { useEffect, useId, useState, type ReactNode } from "react";
import { ArrowLeft, X } from "lucide-react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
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
import {
  agentsClient,
  type Agent,
  type AgentChanges,
  type AgentSaved,
} from "@/features/agents/client";
import { MemoryList } from "@/features/agents/MemoryList";
import { useChatClient, type HarnessOptions } from "@/features/chats/client";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { Project } from "@/lib/api/client";

const DEFAULT_MODEL = "default";

const draftOfAgent = (agent: Agent | null) => ({
  name: agent?.name ?? "",
  handle: agent?.handle ?? "",
  avatar: agent?.avatar ?? "",
  description: agent?.description ?? "",
  instructions: agent?.instructions ?? "",
  preferences: agent?.preferences ?? "",
  harness: agent?.runs_with.harness ?? "claude-code",
  model: agent?.runs_with.model ?? null,
  advisers: agent?.advisers ?? [],
});
type Draft = ReturnType<typeof draftOfAgent>;

const TEXT_FIELDS = [
  "name",
  "handle",
  "avatar",
  "description",
  "instructions",
  "preferences",
] as const;

/** Only what differs from the saved profile, so a save overwrites nothing else. */
function changesFrom(saved: Draft, draft: Draft): AgentChanges {
  const changes: AgentChanges = {};
  for (const field of TEXT_FIELDS)
    if (draft[field] !== saved[field]) changes[field] = draft[field];
  if (draft.harness !== saved.harness || draft.model !== saved.model)
    changes.runs_with = { harness: draft.harness, model: draft.model };
  if (draft.advisers.join() !== saved.advisers.join())
    changes.advisers = draft.advisers;
  return changes;
}

function Field({
  label,
  hint,
  children,
}: {
  label: string;
  hint?: string;
  children: (id: string) => ReactNode;
}) {
  const id = useId();
  return (
    <div className="agent-field">
      <Label htmlFor={id}>{label}</Label>
      {children(id)}
      {hint && <p className="agent-hint">{hint}</p>}
    </div>
  );
}

/** Which other Agents this one may ask a question while it answers. */
function Advisers({
  self,
  chosen,
  onChange,
}: {
  self: string;
  chosen: string[];
  onChange: (advisers: string[]) => void;
}) {
  const [others, setOthers] = useState<Agent[]>([]);
  useEffect(() => {
    let current = true;
    agentsClient.list().then(
      (agents) =>
        current && setOthers(agents.filter((agent) => agent.id !== self)),
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [self]);
  if (!others.length) return null;
  return (
    <fieldset className="agent-field agent-advisers">
      <legend>Can ask for advice</legend>
      {others.map((agent) => (
        <label key={agent.id}>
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
          {agent.name}
        </label>
      ))}
    </fieldset>
  );
}

/** An Agent's settings: who it is, what it is told, and what it runs with. */
export function ProfileForm({
  agent,
  projects,
  onSaved,
  onBack,
  children,
  initial,
  above,
  onEdit,
}: {
  /** Told what differs from the saved profile after each edit. */
  onEdit?: (changes: AgentChanges) => void;
  /** null creates one. */
  agent: Agent | null;
  projects?: readonly Project[] | undefined;
  /** A proposed profile to review; none of it is saved until the person saves. */
  initial?: AgentChanges;
  /** Shown before the fields. */
  above?: ReactNode;
  onSaved: (saved: AgentSaved) => void;
  /** Shown under the settings. */
  children?: ReactNode;
  onBack: () => void;
}) {
  const [saved, setSaved] = useState(() => draftOfAgent(agent));
  const [draft, setDraft] = useState<Draft>(() => ({
    ...saved,
    ...Object.fromEntries(
      TEXT_FIELDS.flatMap((field) =>
        initial?.[field] === undefined ? [] : [[field, initial[field]]],
      ),
    ),
    ...initial?.runs_with,
  }));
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

  const set = (patch: Partial<Draft>) => {
    const next = { ...draft, ...patch };
    setDraft(next);
    onEdit?.(changesFrom(saved, next));
  };
  const changes = changesFrom(saved, draft);
  const dirty = Object.keys(changes).length > 0;
  // These reach the Automations too; the rest is the person's own.
  const shared =
    "name" in changes || "instructions" in changes || "runs_with" in changes;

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
        const next = draftOfAgent(result.agent);
        setSaved(next);
        setDraft(next);
        setKept(result.automations.length ? result.unattended_kept : null);
        onSaved(result);
      },
      (error: unknown) => {
        setSaving(false);
        setFailure(describeFailure(error, "save the profile"));
      },
    );
  };

  const title = agent?.name ?? "New Agent";
  return (
    <section
      className="ticket-detail chat-pane"
      aria-label={`${title} profile`}
    >
      <div className="detail-header">
        <div className="detail-title-group">
          <IconButton label="Back" onClick={onBack}>
            <ArrowLeft aria-hidden />
          </IconButton>
          <h2 className="chat-head-title">{title}</h2>
        </div>
        <div className="detail-actions">
          <IconButton label="Close profile" onClick={onBack}>
            <X aria-hidden />
          </IconButton>
        </div>
      </div>
      <div className="agent-form">
        <div className="agent-column">
          <form
            className="agent-fields"
            onSubmit={(event) => {
              event.preventDefault();
              if (draft.name.trim() && dirty && !saving) save();
            }}
          >
            {above}
            {failure && <FailureAlert size="compact" failure={failure} />}
            {agent?.handle_ambiguous && (
              <Alert tone="attention" size="compact">
                <AlertDescription>
                  Another Agent also uses @{agent.handle}. Change one of them.
                </AlertDescription>
              </Alert>
            )}
            <Field label="Name">
              {(field) => (
                <Input
                  id={field}
                  value={draft.name}
                  onChange={(event) => set({ name: event.target.value })}
                />
              )}
            </Field>
            {agent && (
              <Field label="Handle" hint="Used to mention this Agent.">
                {(field) => (
                  <Input
                    id={field}
                    value={draft.handle}
                    onChange={(event) => set({ handle: event.target.value })}
                  />
                )}
              </Field>
            )}
            <Field label="Avatar" hint="An emoji or two letters.">
              {(field) => (
                <Input
                  id={field}
                  value={draft.avatar}
                  onChange={(event) => set({ avatar: event.target.value })}
                />
              )}
            </Field>
            <Field label="Description">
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
                <Textarea
                  id={field}
                  value={draft.instructions}
                  onChange={(event) =>
                    set({ instructions: event.target.value })
                  }
                />
              )}
            </Field>
            <Field
              label="Preferences"
              hint="For your own Chats. Automations don’t see these."
            >
              {(field) => (
                <Textarea
                  id={field}
                  value={draft.preferences}
                  onChange={(event) => set({ preferences: event.target.value })}
                />
              )}
            </Field>
            <Field label="Runs with">
              {(field) => (
                <Select
                  value={draft.harness}
                  onValueChange={(harness) => set({ harness, model: null })}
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
                    set({ model: model === DEFAULT_MODEL ? null : model })
                  }
                >
                  <SelectTrigger id={field}>
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value={DEFAULT_MODEL}>Default</SelectItem>
                    {draft.model &&
                      !models?.some((model) => model.id === draft.model) && (
                        <SelectItem value={draft.model}>
                          {draft.model}
                        </SelectItem>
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
            {agent && (
              <Advisers
                self={agent.id}
                chosen={draft.advisers}
                onChange={(advisers) => set({ advisers })}
              />
            )}
            {shared && automations.length > 0 && (
              <p className="agent-hint" role="status">
                Also changes {automations.join(", ")} from its next run.
              </p>
            )}
            {kept && (
              <Alert tone="attention" size="compact">
                <AlertDescription>
                  Automations keep the Chat app they had. {kept}
                </AlertDescription>
              </Alert>
            )}
            <div>
              <Button
                type="submit"
                disabled={!draft.name.trim() || !dirty || saving}
              >
                {agent ? "Save" : "Create"}
              </Button>
            </div>
          </form>
          {agent && (
            <MemoryList
              agentId={agent.id}
              name={agent.name}
              harness={agent.runs_with.harness}
              projects={projects}
            />
          )}
          {children}
        </div>
      </div>
    </section>
  );
}
