import { useContext, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useChatRequests } from "@/features/chats/chat-contexts";
import {
  unavailableChatClient,
  useChatClient,
} from "@/features/chats/client-core";
import { draftOf } from "@/features/chats/drafts";
import { NEW_CHAT } from "@/features/chats/quotes";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { TicketNavigation } from "@/features/tickets/navigation";
import { client } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { SettingsNavigation, ViewNavigation } from "@/lib/settings-navigation";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import type { Added } from "./added";
import { useAgentsQuestions, type TemplatePart } from "./api";
import type { DialogRow } from "./choice";
import { LetAgentsStartRow } from "./LetAgentsStart";
import { RouteArt } from "./RouteArt";
import { TemplateNeeds } from "./TemplateNeeds";
import type { Template } from "./template-file";
import "./templates.css";

const words = new Intl.ListFormat("en-US");

const ICONS: Partial<Record<TemplatePart, DesktopIconName>> = {
  types: "Shapes",
  workflows: "Workflow",
  fields: "SlidersHorizontal",
  tags: "Tag",
  instructions: "BookOpenText",
  agents: "Bot",
  automations: "Workflow",
};

/** What a template made here, and what to do with it now. */
export function AddedPage({
  template,
  added,
}: {
  template: Template;
  added: Added;
}) {
  const settings = useContext(SettingsNavigation);
  const view = useContext(ViewNavigation);
  const fineTune = useFineTune(template, added);
  const open: Partial<Record<TemplatePart, () => void>> = {
    ...(settings && {
      types: () => settings("ticket-types"),
      workflows: () => settings("workflow"),
      fields: () => settings("workflow"),
      tags: () => settings("tags"),
      instructions: () => settings("instructions"),
    }),
    ...(view && {
      agents: () => view("agents"),
      automations: () => view("automations"),
    }),
  };
  // How far the yes got: an Agent's steps wait until a person answers.
  const questions = useAgentsQuestions();
  const made = new Set(
    added.rows.find(({ part }) => part === "workflows")?.names,
  );
  const withAgents = template.data.workflows.filter(
    (workflow) =>
      made.has(workflow.name) &&
      workflow.steps.some((step) => typeof step.who === "object"),
  ).length;
  const waiting = (questions.value ?? []).filter(({ workflow_id }) =>
    added.workflows.includes(workflow_id),
  ).length;
  const untouched = !questions.value || waiting >= withAgents;
  const describe = (row: DialogRow) => {
    if (row.part === "agents")
      return untouched
        ? row.added.replace(/read-only$/, "read-only for now")
        : row.added.replace(/, read-only$/, "");
    if (row.part === "automations" && !untouched)
      return row.added.replace(
        "all switched off",
        waiting ? "some switched off" : "all switched on",
      );
    return row.added;
  };
  const moved = added.taken.length
    ? `${words.format(added.taken)} ${added.taken.length === 1 ? "follows" : "follow"} the new workflow now. Nothing else you had was changed.`
    : added.project
      ? "The rest of your Workspace is unchanged."
      : "Nothing you had was changed or removed.";

  return (
    <div className="tpl-ready">
      <header>
        <h2>Your setup is ready</h2>
        <p>
          {template.data.name} was added to{" "}
          {added.project ? added.where : "your Workspace"}.{" "}
          {added.follows ?? moved}
        </p>
      </header>
      <FirstTicket template={template} added={added} untouched={untouched} />
      <TemplateNeeds needs={added.needs} />
      <LetAgentsStartRow
        workflows={added.workflows}
        title="Make it fit"
        started={
          withAgents > 0 && (
            <SettingsRow
              leading={<DesktopIcon name="Zap" />}
              title="The Agents start by themselves"
              description="On this computer, when a ticket arrives at their step."
              {...(view && {
                openText: "Open Automations",
                onOpen: () => view("automations"),
              })}
            />
          )
        }
        more={
          fineTune && (
            <SettingsRow
              leading={<DesktopIcon name="Sparkles" />}
              title="Fine-tune it in a Chat"
              description="Say what is different for you, and an Agent helps you change it."
              openText="Open Chat"
              onOpen={() => void fineTune()}
            />
          )
        }
      />
      <SettingsSection title="What was added">
        <SettingsList role="list" aria-label="What was added">
          {added.rows
            .filter((row) => row.added)
            .map((row) => (
              <SettingsRow
                key={row.part}
                role="listitem"
                leading={<DesktopIcon name={ICONS[row.part] ?? "FileText"} />}
                title={row.label}
                description={describe(row)}
                {...(open[row.part] && {
                  onOpen: open[row.part]!,
                  openLabel: `Open ${row.label}`,
                })}
              />
            ))}
        </SettingsList>
      </SettingsSection>
    </div>
  );
}

/**
 * Opens the app's ordinary New Chat, in the Project the template went to, with
 * a first message written and not sent. Null where this build has no Chat.
 */
function useFineTune(template: Template, added: Added) {
  const client = useChatClient();
  const { requestChat } = useChatRequests();
  if (client === unavailableChatClient) return null;
  const { project, where } = added;
  return async () => {
    const folder = project
      ? await client.projectFolder(project).catch(() => null)
      : null;
    // Words the person typed there are theirs and stay.
    const draft = draftOf(client, NEW_CHAT);
    if (draft.canPrefill())
      draft.setText(
        `I just added the ${template.data.name} template to ${project ? where : "my Workspace"}. Ask me what is different here, then update its instructions to match. For ticket types and workflows, tell me what to change in Settings.`,
        [],
        true,
      );
    requestChat({
      kind: "new",
      ...(project && {
        start: {
          project: { kind: "project", id: project, title: where },
          folder,
        },
      }),
    });
  };
}

/** The first ticket, written on the way it will take. */
function FirstTicket({
  template,
  added,
  untouched,
}: {
  template: Template;
  added: Added;
  /** Nobody starts by itself yet. */
  untouched: boolean;
}) {
  const setup = useWorkflowSetup();
  const wrote = useWrote();
  const openTicket = useContext(TicketNavigation);
  const [picked, setPicked] = useState<string | null>(null);
  const [title, setTitle] = useState("");
  const [busy, setBusy] = useState(false);
  const [made, setMade] = useState<{ reference: string; title: string }>();
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const types = (setup.value?.ticket_types ?? []).filter((type) =>
    added.types.some((name) => name.toLowerCase() === type.name.toLowerCase()),
  );
  const type = types.find(({ id }) => id === picked) ?? types[0];
  if (!type) return null;
  const followed = setup.value?.follows?.find(
    (follow) =>
      follow.project_id === added.project && follow.ticket_type_id === type.id,
  )?.workflow_id;
  const start = setup.value?.workflows
    .find(({ id }) => id === (followed ?? type.workflow_id))
    ?.steps.find((step) => step.start);

  async function create() {
    if (!title.trim() || busy || !type) return;
    setBusy(true);
    setFailure(null);
    try {
      const ticket = await client.createTicket(
        title.trim(),
        type.description,
        start?.kind ?? "Todo",
        added.project,
        null,
        [],
        false,
        undefined,
        [],
        start?.id,
        type.id,
      );
      setMade({ reference: ticket.reference, title: ticket.title });
      setTitle("");
      void wrote();
    } catch (reason) {
      setFailure(describeFailure(reason, "create the ticket"));
    } finally {
      setBusy(false);
    }
  }

  const chips = (
    <div className="tpl-chips">
      {start && (
        <span className="tpl-chip">
          <StatusIcon status={start.kind} color={start.color} decorative />
          {start.name}
        </span>
      )}
      {types.length > 1 && !made ? (
        <Select value={type.id} onValueChange={setPicked}>
          <SelectTrigger size="sm" aria-label="Type">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {types.map((one) => (
              <SelectItem key={one.id} value={one.id}>
                <TicketTypeMark type={one} />
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      ) : (
        <span className="tpl-chip">
          <TicketTypeMark type={type} />
        </span>
      )}
    </div>
  );

  return (
    <section
      className="tpl-stage tpl-first"
      data-tag-color={template.data.color}
      aria-label="Your first ticket"
    >
      <span className="tpl-first-art">
        <RouteArt template={template} />
      </span>
      {made ? (
        <div className="tpl-ticket">
          <header>
            <span className="tpl-first-reference">{made.reference}</span>
            <h3>{made.title}</h3>
            {chips}
          </header>
          <footer>
            <Button
              type="button"
              size="compact"
              variant="ghost"
              onClick={() => setMade(undefined)}
            >
              Write another
            </Button>
            <Button
              type="button"
              size="compact"
              onClick={() => openTicket?.(made.reference)}
            >
              Open ticket
            </Button>
          </footer>
        </div>
      ) : (
        <form
          className="tpl-ticket"
          onSubmit={(event) => {
            event.preventDefault();
            void create();
          }}
        >
          <header>
            <textarea
              className="tpl-first-title"
              rows={2}
              maxLength={200}
              value={title}
              aria-label="Title of your first ticket"
              placeholder="Write your first ticket…"
              onChange={(event) =>
                setTitle(event.currentTarget.value.replace(/\n/g, " "))
              }
              onKeyDown={(event) => {
                if (event.key !== "Enter" || event.nativeEvent.isComposing)
                  return;
                event.preventDefault();
                void create();
              }}
            />
            {chips}
          </header>
          {failure && <FailureAlert failure={failure} />}
          <footer>
            <span>{untouched && "No Agent starts by itself yet"}</span>
            <Button
              type="submit"
              size="compact"
              disabled={!title.trim() || busy}
            >
              Create ticket
            </Button>
          </footer>
        </form>
      )}
    </section>
  );
}
