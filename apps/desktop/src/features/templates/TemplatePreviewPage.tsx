import { useEffect, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { useStatusLine } from "@/components/ui/use-status-line";
import { AgentFace } from "@/features/agents/AgentFace";
import { SettingsDrillIn } from "@/features/settings/layout/SettingsDrillIn";
import type { SettingsPageMeta } from "@/features/settings/settings-sections";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import type { Project } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { FailureAlert } from "@/components/ui/failure-alert";
import { plural } from "@/lib/format";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import { AddedPage } from "./AddedPage";
import { forgetAdded, isFresh, recallAdded, seen } from "./added";
import { MoreTemplates } from "./MoreTemplates";
import {
  templatesClient,
  type TemplatePart,
  type TemplatePreview,
} from "./api";
import { emptyChoice, PARTS } from "./choice";
import { LetAgentsStartRow } from "./LetAgentsStart";
import { TemplateNeeds } from "./TemplateNeeds";
import {
  automationsOf,
  countParts,
  workflowOf,
  type Template,
} from "./template-file";
import { StepOwner, TemplateStage } from "./TemplateStage";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { UseDialog } from "./UseDialog";

type View = "how" | "result" | TemplatePart;

/** Automations start Agents at steps, so they need both. */
const needsMore = (part: TemplatePart, out: readonly TemplatePart[]) =>
  part === "automations" &&
  (out.includes("agents") || out.includes("workflows"));

/** Everything a template holds and an example. Looking adds nothing. */
export function TemplatePreviewPage({
  template,
  projects,
  meta,
  onBack,
  banner,
  actions,
  others = [],
  onOpen,
}: {
  template: Template;
  projects: readonly Project[];
  meta: SettingsPageMeta;
  onBack: () => void;
  /** Said above the template, such as where an opened file came from. */
  banner?: (added: boolean) => ReactNode;
  /** More actions beside "Use this template". */
  actions?: ReactNode;
  others?: readonly Template[];
  onOpen?: (id: string) => void;
}) {
  const [view, setView] = useState<View>("how");
  const [type, setType] = useState(template.data.types[0]?.name);
  const [without, setWithout] = useState<TemplatePart[]>([]);
  const [using, setUsing] = useState(false);
  const [added, setAdded] = useState(() => recallAdded(template.id));
  const [ready, setReady] = useState(() => isFresh(template.id));
  const [needs, setNeeds] = useState<TemplatePreview["needs"]>();
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const wrote = useWrote();
  const line = useStatusLine();
  const counts = countParts(template);
  const workflow = workflowOf(template, type);
  const example =
    template.data.examples.find((entry) => entry.type === type) ??
    template.data.examples[0];

  // Once shown, the page is the preview again the next time it opens.
  useEffect(() => {
    if (ready) seen();
  }, [ready]);

  // What isn't ready here is said before anything is added.
  useEffect(() => {
    let current = true;
    templatesClient.preview(template.file, emptyChoice(without)).then(
      (preview) => {
        if (current) setNeeds(preview.needs);
      },
      () => {},
    );
    return () => {
      current = false;
    };
  }, [template, without]);

  async function undo(id: string) {
    setFailure(null);
    try {
      await templatesClient.undo(crypto.randomUUID(), id);
      forgetAdded(template.id);
      setAdded(undefined);
      setReady(false);
      void wrote();
      line.show({ message: `Took back ${template.data.name}` });
    } catch (reason) {
      setFailure(describeFailure(reason, "undo the template"));
    }
  }

  const isOut = (part: TemplatePart) =>
    without.includes(part) || needsMore(part, without);

  const row = (id: View, label: string, count?: number) => (
    <button
      type="button"
      className="tpl-rail-row"
      data-state={view === id ? "checked" : "unchecked"}
      aria-current={view === id || undefined}
      onClick={() => setView(id)}
    >
      <DesktopIcon name={ICONS[id]} size={16} />
      <span>{label}</span>
      {count !== undefined && <span className="tpl-rail-count">{count}</span>}
    </button>
  );

  return (
    <SettingsDrillIn
      parent="templates"
      onBack={onBack}
      label={template.data.name}
      icon={meta.icon}
      compactHeader
      headerAction={
        ready && added ? (
          <span className="tpl-bar-action">
            <Button
              type="button"
              size="compact"
              variant="outline"
              onClick={() => void undo(added.id)}
            >
              <DesktopIcon name="Undo2" data-icon="inline-start" />
              Undo
            </Button>
          </span>
        ) : (
          <span className="tpl-bar-action">
            {added && (
              <>
                <span className="tpl-bar-added tpl-bar-long">
                  Added to {added.where}
                </span>
                <Button
                  type="button"
                  size="compact"
                  variant="ghost"
                  onClick={() => void undo(added.id)}
                >
                  Undo
                </Button>
              </>
            )}
            {actions}
            <Button
              type="button"
              size="compact"
              aria-label="Use this template"
              onClick={() => setUsing(true)}
            >
              <span>
                Use<span className="tpl-bar-long"> this template</span>
              </span>
            </Button>
          </span>
        )
      }
    >
      {ready && added ? (
        <div className="tpl tpl-page">
          {failure && <FailureAlert failure={failure} />}
          <AddedPage template={template} added={added} />
        </div>
      ) : (
        <div className="tpl tpl-page">
          {failure && <FailureAlert failure={failure} />}
          {banner?.(Boolean(added))}
          <TemplateNeeds needs={added ? added.needs : needs} />
          <div className="tpl-lead">
            <p>{template.data.for}</p>
            <p>
              {plural(counts.types, "type")} ·{" "}
              {plural(counts.workflows, "workflow")} ·{" "}
              {plural(counts.agents, "Agent")}
            </p>
          </div>
          {added && (
            <div className="tpl-added">
              <LetAgentsStartRow workflows={added.workflows} />
            </div>
          )}
          <div className="tpl-window">
            <div className="tpl-window-main">
              {(view === "how" || view === "result") &&
                template.data.types.length > 0 && (
                  <div className="tpl-window-bar">
                    <div className="tpl-types">
                      <SegmentedControl
                        variant="section"
                        aria-label="Ticket type"
                        value={type ?? ""}
                        onValueChange={setType}
                        options={template.data.types.map((kind) => ({
                          value: kind.name,
                          label: kind.name,
                          icon: (
                            <span aria-hidden="true" className="flex">
                              <TicketTypeMark
                                type={{
                                  id: kind.name,
                                  name: kind.name,
                                  icon: kind.icon ?? "shapes",
                                  color: kind.color ?? "neutral",
                                }}
                                iconOnly
                              />
                            </span>
                          ),
                        }))}
                      />
                    </div>
                    {workflow && (
                      <span>
                        {workflow.name} ·{" "}
                        {plural(workflow.steps.length, "step")}
                      </span>
                    )}
                  </div>
                )}
              {view === "how" ? (
                <TemplateStage template={template} type={type} />
              ) : view === "result" ? (
                <div className="tpl-stage" data-tag-color={template.data.color}>
                  <div className="tpl-result">
                    {example?.result ? (
                      <>
                        <h3>{example.title}</h3>
                        <div className="tpl-result-card">
                          <strong>{example.result.lead}</strong>
                          <p>{example.result.text}</p>
                          {example.result.open && <p>{example.result.open}</p>}
                          <span className="tpl-chip">
                            {example.result.proof}
                          </span>
                        </div>
                      </>
                    ) : (
                      <h3>This template has no example result.</h3>
                    )}
                    <p>
                      An example. Using the template creates no tickets and no
                      evidence.
                    </p>
                  </div>
                </div>
              ) : (
                <div className="tpl-stage" data-tag-color={template.data.color}>
                  <PartSheet
                    template={template}
                    part={view}
                    out={isOut(view)}
                  />
                </div>
              )}
            </div>
            <nav className="tpl-rail" aria-label="What is in the template">
              <div>
                {row("how", "How it works")}
                {row("result", "Example result")}
                <h2>What it adds</h2>
                {PARTS.filter(
                  ({ part }) => counts[part as keyof typeof counts],
                ).map(({ part, label }) => (
                  <div
                    key={part}
                    className="tpl-rail-part"
                    data-out={isOut(part) || undefined}
                  >
                    {row(part, label, counts[part as keyof typeof counts])}
                    <button
                      type="button"
                      role="checkbox"
                      className="tpl-tick"
                      aria-label={`Add ${label.toLowerCase()}`}
                      aria-checked={!isOut(part)}
                      disabled={needsMore(part, without)}
                      onClick={() =>
                        setWithout(
                          without.includes(part)
                            ? without.filter((other) => other !== part)
                            : [...without, part],
                        )
                      }
                    >
                      <i>
                        <DesktopIcon name="Check" size={12} />
                      </i>
                    </button>
                  </div>
                ))}
              </div>
              <p>
                {counts.agents && !without.includes("agents")
                  ? "You get your own copy. Its Agents can only read, and nothing starts by itself, until you allow more."
                  : "You get your own copy. Nothing starts by itself until you allow it."}
              </p>
            </nav>
          </div>
          {onOpen && (
            <MoreTemplates of={template} templates={others} onOpen={onOpen} />
          )}
        </div>
      )}
      {using && (
        <UseDialog
          template={template}
          without={without}
          projects={projects}
          onClose={() => setUsing(false)}
          onAdded={() => {
            setUsing(false);
            setAdded(recallAdded(template.id));
            setReady(isFresh(template.id));
          }}
        />
      )}
    </SettingsDrillIn>
  );
}

const ICONS: Record<View, DesktopIconName> = {
  how: "Route",
  result: "FileCheck",
  types: "Shapes",
  workflows: "Workflow",
  fields: "SlidersHorizontal",
  tags: "Tag",
  instructions: "BookOpenText",
  agents: "Bot",
  automations: "Workflow",
  examples: "FileText",
};

const ABOUT: Record<string, string> = {
  types: "What each kind of ticket asks for, and the workflow it follows.",
  workflows: "The steps a ticket goes through, and who has it at each one.",
  fields: "What you see about a ticket at a glance.",
  tags: "Words to sort tickets by.",
  instructions: "What Agents read before they work.",
  agents: "They can only read at first. You allow more for each workflow.",
  automations:
    "Steps that can start an Agent by themselves. All of them are off at first.",
};

function PartSheet({
  template,
  part,
  out,
}: {
  template: Template;
  part: TemplatePart;
  out: boolean;
}) {
  const { data } = template;
  const label = PARTS.find((entry) => entry.part === part)?.label ?? part;
  const rows: {
    key: string;
    mark?: ReactNode;
    body: ReactNode;
    end?: ReactNode;
  }[] =
    part === "automations"
      ? automationsOf(data).map(({ workflow, step, agent, types }) => {
          const face = data.agents.find(({ name }) => name === agent);
          return {
            key: `${workflow}/${step.name}`,
            mark: (
              <StatusIcon status={step.kind} color={step.color} decorative />
            ),
            body: (
              <>
                <b>{step.name}</b>
                <p>{new Intl.ListFormat("en-US").format(types)}</p>
              </>
            ),
            end: (
              <span className="tpl-runs">
                <AgentFace
                  agent={{ id: agent, avatar: face?.picture ?? "" }}
                  size={18}
                />
                {agent}
                <small>Off</small>
              </span>
            ),
          };
        })
      : part === "types"
        ? data.types.map((type) => ({
            key: type.name,
            body: (
              <>
                <b>
                  <TicketTypeMark
                    type={{
                      id: type.name,
                      name: type.name,
                      icon: type.icon ?? "shapes",
                      color: type.color ?? "neutral",
                    }}
                  />
                </b>
                <p>
                  {type.about}
                  <small>
                    {[
                      type.workflow,
                      type.fields.join(", "),
                      type.agent && `New ones go to ${type.agent}`,
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                  </small>
                  {type.starting_description && (
                    <small>Starts with: {type.starting_description}</small>
                  )}
                </p>
              </>
            ),
          }))
        : part === "workflows"
          ? data.workflows.map((workflow) => ({
              key: workflow.name,
              body: (
                <>
                  <b>{workflow.name}</b>
                  <p>
                    {workflow.steps.map((step) => (
                      <span key={step.name}>
                        {step.name}{" "}
                        <StepOwner template={template} step={step} />
                      </span>
                    ))}
                  </p>
                </>
              ),
            }))
          : part === "fields"
            ? data.fields.map((field) => ({
                key: field.name,
                body: (
                  <>
                    <b>{field.name}</b>
                    <p>
                      {Object.keys(field.options ?? {}).join(", ") ||
                        field.type}
                    </p>
                  </>
                ),
              }))
            : part === "tags"
              ? data.tags.map((tag) => ({
                  key: tag.name,
                  body: <b>{tag.name}</b>,
                }))
              : part === "instructions"
                ? data.instructions.map((entry) => ({
                    key: entry.name,
                    body: (
                      <>
                        <b>{entry.name}</b>
                        <p>{entry.body}</p>
                      </>
                    ),
                  }))
                : data.agents.map((agent) => ({
                    key: agent.name,
                    mark: (
                      <AgentFace
                        agent={{ id: agent.name, avatar: agent.picture ?? "" }}
                        size={24}
                      />
                    ),
                    body: (
                      <>
                        <b>
                          {agent.name} <span>{agent.role}</span>
                        </b>
                        <p>{agent.instructions}</p>
                      </>
                    ),
                  }));
  return (
    <section className="tpl-sheet" aria-label={label}>
      <header>
        <h2>{label}</h2>
        <p>{ABOUT[part]}</p>
      </header>
      {out && (
        <p className="tpl-out">
          {part === "automations"
            ? "Left out. You start every Agent yourself."
            : "Left out. It won’t be added."}
        </p>
      )}
      <div className="tpl-sheet-body" tabIndex={0}>
        <ul className="tpl-rows">
          {rows.map((entry) => (
            <li key={entry.key}>
              <span className="tpl-row-mark">{entry.mark}</span>
              <span>{entry.body}</span>
              {entry.end}
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}
