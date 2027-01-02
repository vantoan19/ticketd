import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import { PaneHeader } from "@/components/ui/list-header";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import { ColorIcon } from "@/features/workflow/StepPanels";
import { WorkflowGraph } from "@/features/workflow/WorkflowGraph";
import { WorkflowStepOwner } from "@/features/workflow/WorkflowStepOwner";
import { moved } from "@/features/workflow/drag";
import type { Step } from "@/features/workflow/steps";
import { useGraphPane } from "@/features/workflow/use-graph-pane";
import { drawnGraphLayout } from "@/features/workflow/drawn-graph-layout";
import type { Project } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { SaveTemplateDialog, type SavedDraft } from "../SaveTemplateDialog";
import { readTemplate } from "../template-file";
import { TemplateStage } from "../TemplateStage";
import { UseDialog } from "../UseDialog";
import {
  draftsClient,
  type DraftSource,
  type StoredDraft,
} from "./draft-client";
import {
  addParts,
  addType,
  editorAgents,
  editorRoutes,
  editorSteps,
  readDraft,
  same,
  settleWays,
  writeDraft,
  type Draft,
} from "./draft-model";
import {
  AgentView,
  FieldView,
  InstructionView,
  LookView,
  TagsView,
} from "./Panels";
import { BuilderChat } from "./BuilderChat";
import { ReviewChanges } from "./ReviewChanges";
import { StepView } from "./StepView";
import { TypeView, type Shown } from "./TypeView";
import { useDraft, type DraftEditing } from "./use-draft";
import "@/features/automations/automations.css";
import "@/features/workflow/workflow.css";
import "@/features/workflow/fields-studio.css";
import "../templates.css";
import "./builder.css";

type Mode = "chat" | "build" | "preview";

/** Too narrow for the Chat beside the draft: it becomes a view of its own. */
const NARROW = "(max-width: 1100px)";

function useNarrow() {
  return useSyncExternalStore(
    (changed) => {
      const media = window.matchMedia?.(NARROW);
      media?.addEventListener("change", changed);
      return () => media?.removeEventListener("change", changed);
    },
    () => !!window.matchMedia?.(NARROW).matches,
  );
}

/**
 * A template being built. Every change goes into its draft, which saves itself;
 * nothing of it reaches the Workspace until the person uses the template.
 */
export function BuilderPage({
  stored,
  projects,
  onBack,
  onSaved,
}: {
  stored: StoredDraft;
  projects: readonly Project[];
  onBack: () => void;
  /** The draft is one of your templates now. */
  onSaved: (kept: {
    id: string;
    name: string;
    file: string;
    draftFile: string;
  }) => void;
}) {
  const editing = useDraft(stored);
  const { draft, missing, edit, undo, redo } = editing;
  const [chosen, setMode] = useState<Mode>("build");
  const narrow = useNarrow();
  // Wide, the Chat is always beside the draft, so it is not a view.
  const mode = chosen === "chat" && !narrow ? "build" : chosen;
  const [reviewing, setReviewing] = useState(false);
  const [typeId, setTypeId] = useState(draft.types[0]?.id);
  const [shown, setShown] = useState<Shown>({ kind: "type" });
  const [using, setUsing] = useState(false);
  const [saving, setSaving] = useState(false);
  const type = draft.types.find(({ id }) => id === typeId) ?? draft.types[0];
  const workflow = draft.types.length
    ? draft.workflows.find(
        ({ name }) => type?.workflow && same(name, type.workflow),
      )
    : draft.workflows[0];
  const empty = !draft.types.length && !draft.workflows.length;

  useEffect(() => {
    // The builder takes the window; `builder.css` puts Settings' sections away.
    document.body.dataset.building = "";
    return () => {
      delete document.body.dataset.building;
    };
  }, []);

  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (event.key.toLowerCase() !== "z" || !(event.metaKey || event.ctrlKey))
        return;
      // A text box has its own undo.
      const target = event.target as HTMLElement;
      if (target.closest("input, textarea, [contenteditable=true]")) return;
      event.preventDefault();
      (event.shiftKey ? redo : undo)();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [undo, redo]);

  const close = () => setShown({ kind: "type" });
  /** The file is made from the stored draft, so it has to be there. */
  const save = () =>
    void editing.settled().then((done) => done && setSaving(true));
  const file = writeDraft(draft);

  function showType(id: string) {
    setTypeId(id);
    close();
  }

  function newType() {
    const id = edit((next) => addType(next).id);
    showType(id);
  }

  return (
    <div className="tpl tpl-builder" data-mode={mode}>
      <PaneHeader
        variant="responsive"
        title={draft.name}
        titleEditor={
          <span className="tpl-name">
            <Input
              key={draft.name}
              variant="inline"
              aria-label="Template name"
              defaultValue={draft.name}
              onBlur={(event) => {
                const name = event.target.value.trim();
                if (name && name !== draft.name)
                  edit((next) => (next.name = name));
                else event.target.value = draft.name;
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter") event.currentTarget.blur();
                if (event.key === "Escape") {
                  event.stopPropagation();
                  event.currentTarget.value = draft.name;
                  event.currentTarget.blur();
                }
              }}
            />
            <DesktopIcon name="Pencil" size={14} />
          </span>
        }
        leading={
          <>
            <IconButton label="Back to Templates" size="sm" onClick={onBack}>
              <DesktopIcon name="ChevronLeft" size={14} />
            </IconButton>
            <span className="tpl-crumbs">
              <span>Workspace</span>
              <span aria-hidden="true">/</span>
              <Button
                type="button"
                variant="ghost"
                size="compact"
                onClick={onBack}
              >
                Templates
              </Button>
              <span aria-hidden="true">/</span>
            </span>
          </>
        }
        actions={
          <>
            <span className="tpl-draft">Draft</span>
            <span className="tpl-wide">
              <IconButton
                label="Undo"
                disabled={!editing.canUndo}
                onClick={undo}
              >
                <DesktopIcon name="Undo2" size={14} />
              </IconButton>
              <IconButton
                label="Redo"
                disabled={!editing.canRedo}
                onClick={redo}
              >
                <DesktopIcon name="Undo2" size={14} className="-scale-x-100" />
              </IconButton>
            </span>
            {missing.length > 0 && !empty && (
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button type="button" variant="ghost" size="compact">
                    {missing.length} to finish
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="max-w-90">
                  <DropdownMenuLabel>Before it can be used</DropdownMenuLabel>
                  {missing.map(({ at, what }) => (
                    <DropdownMenuItem key={`${at} ${what}`}>
                      <span>
                        <strong>{at}</strong> {what}
                      </span>
                    </DropdownMenuItem>
                  ))}
                </DropdownMenuContent>
              </DropdownMenu>
            )}
            <span className="tpl-wide">
              <Button
                type="button"
                variant="outline"
                size="compact"
                disabled={missing.length > 0}
                onClick={save}
              >
                Save…
              </Button>
            </span>
            <span className="tpl-narrow">
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <IconButton label="More">
                    <DesktopIcon name="Ellipsis" size={14} />
                  </IconButton>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem disabled={!editing.canUndo} onSelect={undo}>
                    Undo
                  </DropdownMenuItem>
                  <DropdownMenuItem disabled={!editing.canRedo} onSelect={redo}>
                    Redo
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    disabled={missing.length > 0}
                    onSelect={save}
                  >
                    Save…
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </span>
            <Button
              type="button"
              size="compact"
              disabled={missing.length > 0}
              aria-label="Use this template"
              onClick={() => setUsing(true)}
            >
              <span className="tpl-wide">Use this template</span>
              <span className="tpl-narrow">Use</span>
            </Button>
          </>
        }
      >
        <SegmentedControl
          aria-label="View"
          value={mode}
          onValueChange={setMode}
          options={[
            ...(narrow ? [{ value: "chat" as const, label: "Chat" }] : []),
            { value: "build", label: "Build" },
            {
              value: "preview",
              label: "Preview",
              disabled: draft.types.length === 0,
            },
          ]}
        />
      </PaneHeader>

      {editing.failure && (
        <FailureAlert failure={editing.failure} onRetry={editing.retry} />
      )}
      <div className="tpl-builder-body" data-management-pane="">
        <BuilderChat
          draftId={stored.id}
          chatId={stored.chat_id}
          draft={draft}
          type={type?.name}
          changes={editing.changes.length}
          onReview={() => setReviewing(true)}
        />
        {empty && mode !== "preview" ? (
          <EmptyDraft editing={editing} onNew={newType} />
        ) : (
          <>
            <div className="tpl-builder-main">
              <div className="tpl-window-bar">
                {draft.types.length > 0 && type && (
                  <div className="tpl-types">
                    <SegmentedControl
                      aria-label="Ticket type"
                      value={type.id}
                      onValueChange={showType}
                      options={draft.types.map((one) => ({
                        value: one.id,
                        label: one.name,
                        icon: (
                          <TagChoiceIcon
                            color={one.color ?? "neutral"}
                            icon={
                              one.icon
                                ? { kind: "builtin", glyph: one.icon }
                                : null
                            }
                            size="small"
                          />
                        ),
                      }))}
                    />
                  </div>
                )}
                {mode !== "preview" && (
                  <AddType editing={editing} onNew={newType} />
                )}
              </div>
              {mode === "preview" ? (
                <TemplateStage
                  template={readTemplate(file)}
                  type={type?.name}
                />
              ) : workflow ? (
                <Canvas
                  editing={editing}
                  workflowId={workflow.id}
                  shown={shown}
                  onShow={setShown}
                />
              ) : (
                <p className="tpl-hint">
                  Choose the workflow {type?.name} tickets follow.
                </p>
              )}
            </div>
            {mode !== "preview" &&
              (shown.kind === "step" && workflow ? (
                <StepView
                  key={shown.id}
                  editing={editing}
                  workflow={workflow}
                  stepId={shown.id}
                  focusOutcome={shown.outcome}
                  rename={!!shown.rename}
                  onClose={close}
                />
              ) : shown.kind === "field" ? (
                <FieldView
                  key={shown.id}
                  editing={editing}
                  fieldId={shown.id}
                  onClose={close}
                />
              ) : shown.kind === "instruction" ? (
                <InstructionView
                  key={shown.id}
                  editing={editing}
                  instructionId={shown.id}
                  onClose={close}
                />
              ) : shown.kind === "agent" ? (
                <AgentView
                  key={shown.id}
                  editing={editing}
                  agentId={shown.id}
                  workflow={workflow}
                  onClose={close}
                  onStep={(id) => setShown({ kind: "step", id })}
                />
              ) : shown.kind === "tags" ? (
                <TagsView editing={editing} onClose={close} />
              ) : shown.kind === "look" && type ? (
                <LookView
                  editing={editing}
                  typeId={type.id}
                  onClose={close}
                  onRemoved={close}
                />
              ) : type ? (
                <TypeView
                  editing={editing}
                  type={type}
                  workflow={workflow}
                  onShow={setShown}
                />
              ) : null)}
          </>
        )}
      </div>
      {reviewing && (
        <ReviewChanges editing={editing} onClose={() => setReviewing(false)} />
      )}
      {saving && (
        <SaveTemplateDialog
          projects={projects}
          draft={savedDraft(editing.id, file)}
          onClose={() => setSaving(false)}
          onSaved={(kept) => {
            setSaving(false);
            onSaved({ ...kept, draftFile: file });
          }}
        />
      )}
      {using && (
        <UseDialog
          template={readTemplate(file)}
          without={[]}
          projects={projects}
          onClose={() => setUsing(false)}
          onAdded={() => setUsing(false)}
        />
      )}
    </div>
  );
}

function savedDraft(id: string, file: string): SavedDraft {
  const { data } = readTemplate(file);
  return {
    id,
    name: data.name,
    audience: data.for,
    author: data.author === "Not given" ? undefined : data.author,
  };
}

/** The menu that adds a ticket type: a new one, or a copy of what you set up. */
function AddType({
  editing,
  onNew,
  label = "Add type",
  lead = false,
}: {
  editing: DraftEditing;
  onNew: () => void;
  label?: string;
  /** The one thing to do on the page, drawn as a button with its menu. */
  lead?: boolean;
}) {
  const setup = useWorkflowSetup();
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const types = setup.value?.ticket_types ?? [];

  async function copy(source: DraftSource) {
    setFailure(null);
    try {
      const file = await draftsClient.source(source, editing.draft.name);
      editing.edit((draft: Draft) => addParts(draft, readDraft(file)));
    } catch (reason) {
      setFailure(describeFailure(reason, "copy what you set up"));
    }
  }

  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            type="button"
            variant={lead ? "outline" : "ghost"}
            size="compact"
          >
            <DesktopIcon name="Plus" size={14} />
            {label}
            {lead && <DesktopIcon name="ChevronDown" size={14} />}
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent>
          <DropdownMenuItem onSelect={onNew}>
            <DesktopIcon name="Plus" size={14} />
            New type
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuLabel>From your Workspace</DropdownMenuLabel>
          {types.map((kind) => (
            <DropdownMenuItem
              key={kind.id}
              onSelect={() => void copy({ kind: "type", name: kind.name })}
            >
              <TagChoiceIcon
                color={kind.color}
                icon={kind.icon ? { kind: "builtin", glyph: kind.icon } : null}
                size="small"
              />
              {kind.name}
            </DropdownMenuItem>
          ))}
          <DropdownMenuItem onSelect={() => void copy({ kind: "everything" })}>
            <DesktopIcon name="LayoutGrid" size={14} />
            Everything you set up
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      {failure && <FailureAlert failure={failure} size="compact" />}
    </>
  );
}

function EmptyDraft({
  editing,
  onNew,
}: {
  editing: DraftEditing;
  onNew: () => void;
}) {
  return (
    <div className="tpl-empty">
      <div className="tpl-empty-art" aria-hidden="true">
        <span>
          <DesktopIcon name="UserRound" size={16} />
        </span>
        <i />
        <i />
        <b>
          <DesktopIcon name="Sparkles" size={24} />
        </b>
      </div>
      <h2>Nothing here yet</h2>
      <p>
        Tell the Chat what you do and watch it take shape. Or begin with one
        kind of ticket: a new one, or one you have.
      </p>
      <AddType editing={editing} onNew={onNew} label="Add a ticket type" lead />
    </div>
  );
}

/** The type's Workflow as Settings draws it, over the draft. */
function Canvas({
  editing,
  workflowId,
  shown,
  onShow,
}: {
  editing: DraftEditing;
  workflowId: string;
  shown: Shown;
  onShow: (shown: Shown) => void;
}) {
  const { draft, edit } = editing;
  const workflow = draft.workflows.find(({ id }) => id === workflowId)!;
  const { canvas, paneWidth, paneHeight } = useGraphPane();
  const cards = useRef(new Map<string, HTMLButtonElement>());
  const steps = editorSteps(workflow, draft.agents);
  const routes = editorRoutes(steps);
  const layout = drawnGraphLayout(steps, routes);
  const agents = editorAgents(draft.agents);
  const active = shown.kind === "step" ? shown.id : undefined;
  const selected = useRef(active);
  useEffect(() => {
    // Closing the panel gives focus back to the card it was for.
    if (selected.current && !active)
      cards.current.get(selected.current)?.focus({ preventScroll: true });
    selected.current = active;
  }, [active]);

  const change = (act: (steps: Draft["workflows"][number]) => void): void => {
    edit((next) => {
      const found = next.workflows.find(({ id }) => id === workflowId);
      if (found) act(found);
    });
  };

  function insert(index: number) {
    const id = crypto.randomUUID();
    change((found) => {
      let name = "New step";
      for (let n = 2; found.steps.some((one) => same(one.name, name)); n += 1)
        name = `New step ${n}`;
      found.steps.splice(index, 0, {
        id,
        name,
        kind: index === 0 ? "Todo" : "In progress",
        who: "you",
        outcomes: [],
      });
      settleWays(found);
    });
    onShow({ kind: "step", id, rename: true });
  }

  function card(step: Step) {
    return (
      <button
        type="button"
        className="wf-card"
        ref={(button) => {
          if (button) cards.current.set(step.key, button);
          else cards.current.delete(step.key);
        }}
        aria-pressed={active === step.key}
        aria-label={`${step.name}, ${step.kind}`}
        onClick={() => onShow({ kind: "step", id: step.key })}
      >
        <span className="wf-card-kind wf-graph-title">
          <ColorIcon item={step} />
          <span className="wf-card-name">{step.name}</span>
          {workflow.steps.some((one) => one.id === step.key && one.start) && (
            <span className="wf-graph-start">Start</span>
          )}
        </span>
        <WorkflowStepOwner kind={step.kind} who={step.who} agents={agents} />
      </button>
    );
  }

  return (
    <div ref={canvas} className="wf-canvas q-scroll tpl-canvas">
      <WorkflowGraph
        name={workflow.name}
        steps={steps}
        layout={layout}
        paneWidth={paneWidth}
        paneHeight={paneHeight}
        drawn
        activeStep={active}
        busy={false}
        card={card}
        onInsert={(index) => insert(index)}
        onMove={(from, to) =>
          change((found) => {
            found.steps = moved(found.steps, from, to);
            settleWays(found);
          })
        }
        onOutcome={(step, id) =>
          onShow({ kind: "step", id: step.key, outcome: { id } })
        }
      />
      {!steps.length && (
        <Button type="button" variant="outline" onClick={() => insert(0)}>
          <DesktopIcon name="Plus" size={14} />
          Add step
        </Button>
      )}
    </div>
  );
}
