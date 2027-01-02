/** Workflow fields, arranged on a sample ticket and on that ticket's card. */
import { m } from "motion/react";
import {
  Fragment,
  useContext,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type PointerEvent,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Presence } from "@/components/ui/motion";
import { useStatusLine } from "@/components/ui/use-status-line";
import { StepPanel } from "@/features/automations/StepPanel";
import "@/features/automations/automations.css";
import { agentsRead } from "@/features/agents/reads";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import { AssignedFace } from "@/features/tickets/AssignedFace";
import { CardValue } from "@/features/tickets/CardFields";
import { DraftPropertyPicker } from "@/features/tickets/DraftPropertyPicker";
import { FIELD_ICONS } from "@/features/tickets/field-look";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import "@/features/tickets/status-glyph.css";
import "@/features/tickets/ticket-board.css";
import { plansRead } from "@/features/tickets/ticket-workspace-reads";
import { ticketTypeChoices } from "@/features/tickets/ticket-type-choices";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  client as tickets,
  type FieldType,
  type FieldValue,
  type Project,
} from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  projectFieldsClient as client,
  type FieldPlace,
  type FieldRemoval,
  type ProjectFieldDetail,
} from "@/lib/api/project-fields";
import { enterTransition, spring } from "@/lib/motion-tokens";
import type { TicketStatus } from "@/lib/statuses";
import {
  fillRead,
  read,
  skip,
  ticketTagVocabularyRead,
} from "@/lib/workspace-reads";
import { useRead } from "@/lib/workspace-reads/use-read";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import { fieldAskedBy, fieldOffered } from "@/features/tickets/fields";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { aside, dragFrom, landing, moved, zoomOf } from "./drag";
import "./workflow.css";
import "./fields-studio.css";
import { projectFieldsRead as fieldsRead } from "./fields-read";
import { FieldPlacement, FieldSettings, type Saved } from "./FieldSettings";
import { ShownValue, TypeNames, type Shown } from "./FieldLooks";
import {
  EXAMPLES,
  TILES,
  TYPE_LABELS,
  TYPES,
  freeName,
  isChoice,
  placementNames,
  type PlacementType,
} from "./field-types";
import { WorkflowNavigation } from "./navigation";

const excludedFieldsRead = read({
  key: "excluded-project-fields",
  call: client.excluded,
  failure: "load fields left out of the Project",
});
/** The ticket everything is shown on: the first in the selected scope's list. */
const sampleRead = read({
  key: "workflow-sample-ticket",
  call: async (project: string | null) => {
    const page = await tickets.findTicketRowPage({
      query: "",
      project,
      unlinked: false,
      plan: null,
      status: null,
      tags: [],
      availability: null,
      family: null,
      order: "Workflow",
      limit: 1,
      offset: 0,
    });
    return page.rows[0] ?? null;
  },
  failure: "load a ticket to show the fields on",
});

const ROW = 36;
const ENGLISH_LIST = new Intl.ListFormat("en");

/** In the list a row slides up and down. Away from it (`out`) a small chip follows the pointer. */
type Drag = {
  id?: string;
  type?: FieldType;
  from: number;
  to: number | null;
  card: boolean;
  out: boolean;
  x: number;
  y: number;
  dy: number;
  settling?: boolean;
};
const inside = (box: DOMRect, x: number, y: number, slack = 0) =>
  x > box.left - slack &&
  x < box.right + slack &&
  y > box.top - slack &&
  y < box.bottom + slack;

export function FieldsStudio({
  project,
  projects,
  onWorkspaceFields,
  initialField,
}: {
  project?: Project | undefined;
  projects: readonly Project[];
  onWorkspaceFields?: (field: string) => void;
  initialField?: string | undefined;
}) {
  const line = useStatusLine();
  const wrote = useWrote();
  const navigate = useContext(WorkflowNavigation);
  const openWorkspace =
    onWorkspaceFields ??
    (navigate
      ? (field: string) => navigate({ tab: "fields", field })
      : undefined);
  const projectId = project?.id ?? null;
  const owner = project?.name ?? "Workspace";
  const listed = useRead(fieldsRead, projectId);
  const leftOut = useRead(excludedFieldsRead, projectId ?? skip);
  const sample = useRead(sampleRead, projectId).value;
  const agents = useRead(agentsRead, null).value;
  const plans = useRead(plansRead, null).value;
  const vocabulary = useRead(ticketTagVocabularyRead, null).value;
  const workflow = useWorkflowSetup().value;
  const [previewTypeId, setPreviewTypeId] = useState<string>();
  /** A move on show before the core has answered. */
  const [override, setOverride] = useState<ProjectFieldDetail[] | null>(null);
  const [selected, setSelected] = useState<string | null>(initialField ?? null);
  const [fresh, setFresh] = useState<string | null>(null);
  const [confirmation, setConfirmation] = useState<FieldRemoval>();
  const [deleting, setDeleting] = useState(false);
  const previewRequest = useRef(0);
  const [drag, setDrag] = useState<Drag | null>(null);
  /** Bumped when rows come or go, so only then do the others glide. */
  const [glide, setGlide] = useState(0);
  const [said, say] = useState("");
  const body = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLOListElement>(null);
  const paper = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLDivElement>(null);
  const focusAfter = useRef<string | null>(null);
  /** Changes run one after another. */
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  useLayoutEffect(() => {
    if (!focusAfter.current) return;
    const target = list.current?.querySelector<HTMLElement>(focusAfter.current);
    if (!target) return;
    target.focus();
    focusAfter.current = null;
  });

  const readOnly = project?.archived === true;
  const fields = override ?? listed.value ?? [];
  const excluded = (leftOut.value ?? []).filter(
    ({ id }) => !fields.some((item) => item.id === id),
  );
  const field =
    fields.find(({ id }) => id === selected) ??
    excluded.find(({ id }) => id === selected);
  const isExcluded = excluded.some(({ id }) => id === selected);
  const inherited = (item: ProjectFieldDetail) =>
    project !== undefined && item.workspace === true;
  const typeGroup = vocabulary?.groups.find(
    ({ name }) => name.toLowerCase() === "type",
  );
  const nativeTypes = workflow?.ticket_types ?? [];
  const types: PlacementType[] = [
    ...nativeTypes.map((type) => ({
      value: type.id,
      name: type.name,
      color: type.color,
      icon: type.icon ? { kind: "builtin" as const, glyph: type.icon } : null,
    })),
    ...(typeGroup
      ? (vocabulary?.tags ?? [])
          .filter(
            (tag) => tag.group_id === typeGroup.id && !tag.converted_to_type,
          )
          .map((tag) => ({
            value: tag.name,
            name: tag.name,
            color: tag.color,
            icon: tag.icon,
          }))
      : []),
  ];
  const previewType =
    previewTypeId === undefined
      ? sample?.ticket_type
      : nativeTypes.find(({ id }) => id === previewTypeId);
  const legacySampleTypes = nativeTypes.length
    ? []
    : types
        .map(({ value }) => value)
        .filter((value) => sample?.tags.includes(value));
  const plan = plans?.find(({ id }) => id === sample?.plan_id);
  const agent =
    sample?.assigned_agent ??
    (agents?.[0] && { ...agents[0], available: true });

  const held = (item: ProjectFieldDetail) =>
    item.type === "agent"
      ? !!sample?.assigned_agent
      : !!sample?.fields?.some(({ id }) => id === item.id);
  const keptExcluded = excluded.filter(held);
  // As on the ticket itself: fields for its type, and any field it has a value for.
  const previewTicket = {
    tags: sample?.tags ?? [],
    ticket_type: previewType,
  };
  const here = (item: ProjectFieldDetail) =>
    fieldOffered(item, previewTicket, held(item));
  const keptSample = (item: ProjectFieldDetail) =>
    sample && held(item) && !fieldAskedBy(item, sample)
      ? sample.reference
      : null;

  /** The ticket's own value, or an example where it has none. It is never written. */
  function valueOf(item: ProjectFieldDetail): Shown {
    const { id, name, type } = item;
    if (type === "agent") return { type, agent };
    const own = sample?.fields?.find((value) => value.id === id);
    if (own) return own;
    if (!isChoice(type)) return { id, name, type, value: EXAMPLES[type]! };
    const value =
      type === "single" ? item.options[0] : item.options.slice(0, 2);
    return value
      ? { id, name, type, value }
      : { type: type as "single", value: undefined };
  }

  function change(
    work: () => Promise<ProjectFieldDetail[] | false | void>,
    failed: (reason: unknown) => void = fail,
  ) {
    const next: Promise<boolean> = queue.current.then(async () => {
      try {
        const result = await work();
        if (result === false) return false;
        await wrote(
          result
            ? { fills: [fillRead(fieldsRead, projectId, result)] }
            : undefined,
        );
        return true;
      } catch (reason) {
        failed(reason);
        return false;
      } finally {
        // A later change still waits: its order stays on show until it lands.
        if (queue.current === next) setOverride(null);
      }
    });
    queue.current = next;
    return next;
  }
  function fail(reason: unknown) {
    line.show({
      tone: "error",
      message: toFailure(reason).message,
      details: describeFailure(reason, "change the fields").details,
    });
  }
  /** A change whose refusal is said beside what was typed. */
  async function save(work: () => Promise<ProjectFieldDetail[] | void>): Saved {
    let why: string | null = null;
    await change(work, (reason) => (why = toFailure(reason).message));
    return why;
  }

  const placeAt = (at: number, list: ProjectFieldDetail[]): FieldPlace =>
    at < list.length ? { before: list[at]!.id } : {};

  function add(type: FieldType, at = fields.length, onCards = false) {
    void change(async () => {
      const before = await client.list(projectId);
      const name = freeName(TYPE_LABELS[type], [
        ...before.map((item) => item.name),
        ...(!project
          ? projects.flatMap((item) =>
              (item.fields ?? []).map((field) => field.name),
            )
          : []),
      ]);
      let result = await client.add(
        projectId,
        { name, kind: type, onCards },
        placeAt(at, fields),
      );
      const id = result.find(
        (item) => !before.some((old) => old.id === item.id),
      )?.id;
      if (!id) return result;
      if (isChoice(type)) {
        await client.addOption(projectId, id, "Option 1", "teal");
        result = await client.addOption(projectId, id, "Option 2", "purple");
      }
      setGlide((n) => n + 1);
      setSelected(id);
      setFresh(id);
      return result;
    });
  }

  function reuse(id: string) {
    if (!project) return;
    void change(async () => {
      const result = await client.addExisting(project.id, id);
      setGlide((n) => n + 1);
      setSelected(id);
      setFresh(null);
      return result;
    });
  }

  /** Take a field away from a Project, this one or another, with Undo. */
  function remove(
    item: { id: string; name: string; workspace?: boolean | undefined },
    from = project,
  ) {
    const fromId = from?.id ?? null;
    if (fromId === null) {
      if (confirmation?.id !== item.id || deleting) return;
      setDeleting(true);
    }
    void change(async () => {
      const own = fromId === projectId;
      if (fromId === null && confirmation) {
        const outcome = await client.removeWorkspace(item.id, confirmation);
        if (outcome.result === "changed") {
          setDeleting(false);
          setConfirmation(outcome.preview);
          line.show({
            message: "Usage changed. Review the current count before deleting.",
          });
          return false;
        }
      } else if (fromId !== null) {
        await client.remove(fromId, item.id);
      }
      if (own) {
        const index = fields.findIndex(({ id }) => id === item.id);
        const neighbor = fields[index + 1] ?? fields[index - 1];
        if (neighbor) focusAfter.current = `[data-field-row="${neighbor.id}"]`;
        setGlide((n) => n + 1);
        open(null);
      }
      line.show({
        message:
          from && item.workspace
            ? `Left ${item.name} out of ${from.name}`
            : own
              ? `Deleted ${item.name}`
              : `Removed ${item.name} from ${from?.name}`,
        undo: async () => {
          await client.restore(fromId, item.id);
          setGlide((n) => n + 1);
          await wrote();
        },
      });
    }).finally(() => {
      if (fromId === null) setDeleting(false);
    });
  }

  function bringBack(item: ProjectFieldDetail) {
    if (!project) return;
    void change(async () => {
      const result = await client.restore(project.id, item.id);
      focusAfter.current = `[data-field-place] [data-field-row="${item.id}"]`;
      return result;
    });
  }

  function requestDelete(item: ProjectFieldDetail) {
    if (project && !item.tickets) {
      remove(item);
      return;
    }
    if (project) {
      setConfirmation({ id: item.id, name: item.name, tickets: item.tickets });
      return;
    }
    const request = ++previewRequest.current;
    void client.previewWorkspaceDelete(item.id).then(
      (preview) => {
        if (request === previewRequest.current) setConfirmation(preview);
      },
      (reason: unknown) => {
        if (request === previewRequest.current) fail(reason);
      },
    );
  }

  function removeOption(item: ProjectFieldDetail, option: string) {
    void change(async () => {
      const removed = await client.removeOption(projectId, item.id, option);
      line.show({
        message: `Deleted ${removed.name}`,
        undo: async () => {
          await client.restoreOption(projectId, item.id, removed.id);
          await wrote();
        },
      });
    });
  }

  /** Put the field at `from` at `to`, beside its new neighbor. */
  function place(from: number, to: number) {
    const order = moved(fields, from, to);
    const item = order[to]!;
    const next = order[to + 1];
    setOverride(order);
    say(`Moved ${item.name} to place ${to + 1} of ${order.length}.`);
    void change(() =>
      client.move(
        projectId,
        item.id,
        next ? { before: next.id } : { after: order[to - 1]!.id },
      ),
    );
  }

  const showOnCards = (id: string, onCards: boolean) =>
    void change(() => client.edit(projectId, id, { onCards }));

  /** A row, or a type from the panel: drop it between two rows, or on the card. */
  function grab(
    event: PointerEvent<HTMLElement>,
    what: { id: string } | { type: FieldType },
    from: number,
  ) {
    if (readOnly) return;
    const zoom = zoomOf(body.current!);
    const origin = body.current!.getBoundingClientRect();
    const sheet = paper.current!.getBoundingClientRect();
    const target = card.current!.getBoundingClientRect();
    const rows = [
      ...list.current!.querySelectorAll<HTMLElement>("[data-field-place]"),
    ].map((node) => {
      const box = node.getBoundingClientRect();
      return { start: box.top, size: box.height };
    });
    const own = "id" in what;
    let last: Drag | null = null;
    dragFrom(event, {
      move: ({ x, y, dy }) => {
        const over = inside(target, x, y, 16);
        const out = !own || !inside(sheet, x, y, 24);
        const to = own
          ? out
            ? null
            : landing(rows, from, rows[from]!.start + rows[from]!.size / 2 + dy)
          : !over && inside(sheet, x, y, 24)
            ? landing(rows, -1, y)
            : null;
        last = {
          ...what,
          from,
          to,
          card: over,
          out,
          x: (x - origin.left) / zoom,
          y: (y - origin.top) / zoom,
          dy: out ? 0 : dy / zoom,
        };
        setDrag(last);
      },
      end: (keep) => {
        const { card: over, to } = last!;
        if (!own) {
          setDrag(null);
          if (keep && over) add(what.type, fields.length, true);
          else if (keep && to !== null) add(what.type, to);
          return;
        }
        const home = keep && to !== null ? to : from;
        if (keep && over) showOnCards(what.id, true);
        setDrag({
          ...last!,
          to: home,
          card: false,
          out: false,
          dy: (home - from) * ROW,
          settling: true,
        });
        setTimeout(() => {
          setDrag(null);
          if (home !== from) place(from, home);
        }, 170);
      },
    });
  }
  const shift = (index: number, id: string) => {
    if (!drag) return undefined;
    const by =
      drag.id === id
        ? drag.dy
        : drag.id
          ? aside(index, drag.from, drag.to ?? drag.from, ROW)
          : drag.to !== null && index >= drag.to
            ? ROW
            : 0;
    return { "--wf-shift": `${by}px` } as CSSProperties;
  };
  const open = (id: string | null) => {
    previewRequest.current += 1;
    setSelected(id);
    setFresh(null);
    setConfirmation(undefined);
  };

  if (!listed.value)
    return (
      <div className="flow-body" data-panel="none">
        {listed.failure && (
          <p className="wf-foot" role="alert">
            {listed.failure.title}.{" "}
            <Button
              variant="ghost"
              size="sm"
              onClick={() => void listed.retry()}
            >
              Retry
            </Button>
          </p>
        )}
      </div>
    );

  const carried = drag?.id
    ? fields.find(({ id }) => id === drag.id)
    : undefined;
  const onCards = fields.filter((item) => item.on_cards && here(item));
  const chips = onCards.filter(({ type }) => type !== "agent");
  const agentOnCard = onCards.some(({ type }) => type === "agent");
  // Choice fields of other Projects that this one could use too.
  const reusable = project
    ? projects.flatMap((other) =>
        other.id === project.id
          ? []
          : (other.fields ?? [])
              .filter((item) => isChoice(item.type) && !item.workspace)
              .map((item) => ({ item, from: other.name })),
      )
    : [];
  const ownFieldIds = new Set(fields.map((own) => own.id));
  const ownFieldNames = new Set(fields.map((own) => own.name.toLowerCase()));
  const seenReusableIds = new Set<string>();
  const shared: { item: (typeof reusable)[number]["item"]; from: string }[] =
    [];
  for (const entry of reusable) {
    const { item } = entry;
    if (
      seenReusableIds.has(item.id) ||
      ownFieldIds.has(item.id) ||
      ownFieldNames.has(item.name.toLowerCase())
    ) {
      continue;
    }
    seenReusableIds.add(item.id);
    shared.push(entry);
  }
  // The tag groups every Project's tickets share.
  const groups = (vocabulary?.groups ?? [])
    .filter(
      (group) =>
        group.scope.includes("tickets") &&
        (!nativeTypes.length || group !== typeGroup),
    )
    .map((group) => group.name);
  const typeCue = nativeTypes.length
    ? " Type is available on every ticket."
    : "";
  const everywhere = groups.length
    ? ` ${ENGLISH_LIST.format(groups)} ${groups.length === 1 ? "is" : "are"} ${project ? "in every Project" : "available on every ticket"}.`
    : "";
  const sampleProject = sample
    ? projects.find(({ id }) => id === sample.project_id)
    : project;
  const status = (sample?.status ?? "In progress") as TicketStatus;
  const slot =
    drag &&
    chips.length < 2 &&
    !carried?.on_cards &&
    carried?.type !== "agent" &&
    drag.type !== "agent";

  return (
    <div ref={body} className="flow-body wf-studio">
      <div className="wf-preview-heading">
        <p className="wf-scope-note">
          {project
            ? `Placement changes apply only to ${owner}. Workspace field definitions are shared.`
            : "Workspace fields are available to tickets with or without a Project."}
        </p>
        {nativeTypes.length > 0 && (
          <div className="wf-preview-choice">
            <span aria-hidden="true">Show the fields on</span>
            <DraftPropertyPicker
              label="Show the fields on"
              display={previewType?.name ?? "No type"}
              icon={
                previewType ? (
                  <TicketTypeMark type={previewType} iconOnly />
                ) : (
                  <DesktopIcon name="Tag" size={14} />
                )
              }
              selected={previewType?.id ?? ""}
              options={ticketTypeChoices(nativeTypes)}
              disabled={false}
              onSelect={setPreviewTypeId}
            />
          </div>
        )}
      </div>
      <div
        className="wf-canvas"
        onClick={(event) => {
          const on = event.target as HTMLElement;
          if (
            event.currentTarget.contains(on) &&
            !on.closest("button, .wf-paper")
          )
            open(null);
        }}
      >
        <div className="wf-sheets">
          <section className="wf-sheet" aria-labelledby="wf-on-ticket">
            <h3 id="wf-on-ticket">
              On the ticket<small>{sample?.reference}</small>
            </h3>
            <div ref={paper} className="wf-paper">
              <dl className="wf-fixed">
                <dt>Status</dt>
                <dd>
                  <StatusIcon
                    status={status}
                    own={sample?.project_status}
                    size={14}
                    decorative
                  />
                  {sample?.project_status?.name ?? status}
                </dd>
                {(nativeTypes.length > 0 || legacySampleTypes.length > 0) && (
                  <>
                    <dt>Type</dt>
                    <dd>
                      {previewType ? (
                        <TicketTypeMark type={previewType} />
                      ) : legacySampleTypes.length > 0 ? (
                        <TypeNames values={legacySampleTypes} types={types} />
                      ) : (
                        "No type"
                      )}
                    </dd>
                  </>
                )}
                <dt>Project</dt>
                <dd>
                  {sampleProject && (
                    <ProjectIcon
                      project={{
                        id: sampleProject.id,
                        title: sampleProject.name,
                      }}
                    />
                  )}
                  {sampleProject?.name ?? "No project"}
                </dd>
                {plan && (
                  <>
                    <dt>Plan</dt>
                    <dd>
                      <DesktopIcon name="Layers" size={14} />
                      {plan.name}
                    </dd>
                  </>
                )}
              </dl>
              <ol
                ref={list}
                className="wf-rows"
                style={{
                  paddingBlockEnd:
                    drag?.type && drag.to !== null ? ROW : undefined,
                }}
                aria-label={`Fields of ${owner}, in order`}
                data-dragging={drag ? "" : undefined}
              >
                <Presence initial={false}>
                  {fields.map((item, index) => (
                    <m.li
                      key={item.id}
                      layout="position"
                      layoutDependency={glide}
                      transition={{
                        ...enterTransition(),
                        layout: spring("glide"),
                      }}
                      data-field-place=""
                      className="wf-row"
                      data-inherited={inherited(item) || undefined}
                      data-selected={selected === item.id || undefined}
                      data-lifted={
                        (drag?.id === item.id && !drag.out) || undefined
                      }
                      data-away={
                        (drag?.id === item.id && drag.out) || undefined
                      }
                      initial={{ opacity: 0 }}
                      animate={{ opacity: 1 }}
                      exit={{ opacity: 0 }}
                    >
                      <div
                        className="wf-shift"
                        data-settling={drag?.settling || undefined}
                        style={shift(index, item.id)}
                      >
                        <button
                          type="button"
                          className="wf-row-main"
                          data-field-row={item.id}
                          aria-pressed={selected === item.id}
                          aria-disabled={readOnly || undefined}
                          aria-label={`${item.name}, ${TYPE_LABELS[item.type]}${inherited(item) ? ", Workspace" : ""}${item.types.length ? `, only on ${placementNames(item.types, types).join(", ")}` : ""}, ${index + 1} of ${fields.length}`}
                          onPointerDown={(event) =>
                            grab(event, { id: item.id }, index)
                          }
                          onClick={() =>
                            !readOnly &&
                            open(selected === item.id ? null : item.id)
                          }
                          onKeyDown={(event) => {
                            if (readOnly) return;
                            if (event.key === "Delete") {
                              if (inherited(item)) {
                                remove(item);
                                return;
                              }
                              open(item.id);
                              requestDelete(item);
                            }
                            const by = !event.altKey
                              ? 0
                              : event.key === "ArrowUp"
                                ? -1
                                : event.key === "ArrowDown"
                                  ? 1
                                  : 0;
                            if (!by) return;
                            event.preventDefault();
                            const to = index + by;
                            if (to < 0 || to >= fields.length) return;
                            setGlide((n) => n + 1);
                            focusAfter.current = `[data-field-row="${item.id}"]`;
                            place(index, to);
                          }}
                        >
                          <span className="wf-grip">
                            <DesktopIcon
                              name={inherited(item) ? "Globe" : "GripVertical"}
                              size={12}
                            />
                          </span>
                          <span className="wf-row-name">
                            {item.name}
                            {project && (
                              <small className="wf-muted">
                                {inherited(item) ? "Workspace" : project.name}
                              </small>
                            )}
                          </span>
                          <span className="wf-row-value">
                            {here(item) ? (
                              <ShownValue shown={valueOf(item)} />
                            ) : (
                              <span className="wf-muted truncate">
                                Not on this ticket
                              </span>
                            )}
                          </span>
                          {item.types.length > 0 && (
                            <span className="wf-only">
                              <TypeNames values={item.types} types={types} />
                            </span>
                          )}
                        </button>
                        {!readOnly && (
                          <IconButton
                            size="icon-compact"
                            data-wf-on-card=""
                            aria-pressed={item.on_cards}
                            label={
                              item.on_cards
                                ? `Take ${item.name} off cards`
                                : `Show ${item.name} on cards`
                            }
                            onClick={() => showOnCards(item.id, !item.on_cards)}
                          >
                            <DesktopIcon name="SquareKanban" size={14} />
                          </IconButton>
                        )}
                      </div>
                    </m.li>
                  ))}
                </Presence>
                {excluded.map((item) => (
                  <li
                    key={item.id}
                    className="wf-row"
                    data-inherited=""
                    data-left-out=""
                    data-selected={selected === item.id || undefined}
                  >
                    <div className="wf-shift">
                      <button
                        type="button"
                        className="wf-row-main"
                        data-field-row={item.id}
                        aria-label={`${item.name}, ${TYPE_LABELS[item.type]}, Workspace, left out`}
                        aria-pressed={selected === item.id}
                        aria-disabled={readOnly || undefined}
                        onClick={() => !readOnly && open(item.id)}
                      >
                        <span className="wf-grip">
                          <DesktopIcon name="Globe" size={12} />
                        </span>
                        <span className="wf-row-name">
                          {item.name}
                          <small className="wf-muted">Workspace</small>
                        </span>
                        <span className="wf-row-value wf-muted">Left out</span>
                      </button>
                      {!readOnly && (
                        <Button
                          variant="ghost"
                          size="compact"
                          aria-label={`Bring back ${item.name}`}
                          onClick={() => bringBack(item)}
                        >
                          Bring back
                        </Button>
                      )}
                    </div>
                  </li>
                ))}
                {drag?.type && drag.to !== null && (
                  <li
                    className="wf-slot"
                    aria-hidden="true"
                    style={{ top: drag.to * ROW }}
                  />
                )}
                {fields.length === 0 &&
                  excluded.length === 0 &&
                  drag?.to == null && (
                    <li className="wf-none">
                      {!project && <span>No Workspace fields are set up.</span>}{" "}
                      Drag a field here, or click one.
                    </li>
                  )}
              </ol>
              {keptExcluded.length > 0 && (
                <details className="wf-kept">
                  <summary>Kept values · {keptExcluded.length}</summary>
                  <dl className="wf-fixed">
                    {keptExcluded.map((item) => (
                      <Fragment key={item.id}>
                        <dt>{item.name}</dt>
                        <dd>
                          <ShownValue shown={valueOf(item)} />
                        </dd>
                      </Fragment>
                    ))}
                  </dl>
                </details>
              )}
              {leftOut.failure && (
                <p className="wf-none" role="alert">
                  {leftOut.failure.title}.{" "}
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => void leftOut.retry()}
                  >
                    Retry
                  </Button>
                </p>
              )}
            </div>
          </section>
          <section
            className="wf-sheet wf-sheet-card"
            aria-labelledby="wf-on-card"
          >
            <h3 id="wf-on-card">On its card</h3>
            <div
              ref={card}
              className="wf-board"
              data-aim={drag ? "" : undefined}
              data-over={drag?.card || undefined}
            >
              <div className="board-card-container">
                <span className="board-card-status wf-card-status">
                  <StatusIcon status={status} own={sample?.project_status} />
                </span>
                <Button variant="card" size="card" asChild>
                  <div>
                    <span className="board-card-top">
                      <span className="ui-reference">{sample?.reference}</span>
                    </span>
                    <span className="board-card-title">
                      {sample?.title ?? "Your next ticket"}
                    </span>
                    {(chips.length > 0 || drag) && (
                      <span className="board-card-fields">
                        {chips.slice(0, 2).map((item) => (
                          <button
                            key={item.id}
                            type="button"
                            className="card-field wf-chip"
                            aria-pressed={selected === item.id}
                            onClick={() => !readOnly && open(item.id)}
                          >
                            {isChoice(item.type) && !item.options.length ? (
                              item.name
                            ) : (
                              <CardValue field={valueOf(item) as FieldValue} />
                            )}
                          </button>
                        ))}
                        {slot && (
                          <span className="wf-chip-slot">
                            {drag.card
                              ? (carried?.name ?? TYPE_LABELS[drag.type!])
                              : "Drop here"}
                          </span>
                        )}
                        {chips.length > 2 && (
                          <span className="card-field-more">
                            +{chips.length - 2}
                          </span>
                        )}
                      </span>
                    )}
                    <span className="board-card-footer">
                      {plan && (
                        <span className="board-card-context">
                          <DesktopIcon name="Layers" size={13} />
                          <span>{plan.name}</span>
                        </span>
                      )}
                    </span>
                  </div>
                </Button>
                {agentOnCard && agent && (
                  <span className="board-card-agent">
                    <AssignedFace agent={agent} size={20} />
                  </span>
                )}
              </div>
            </div>
            <p>
              {chips.length > 2
                ? `Two fit. The other ${chips.length === 3 ? "one waits" : `${chips.length - 2} wait`} behind +${chips.length - 2}.`
                : "Two fit on a card, plus the Agent."}
            </p>
          </section>
        </div>
        <p className="wf-foot">
          {readOnly
            ? `${owner} is archived. Reactivate it to change its fields.`
            : `Drag a field to move it.${typeCue}${everywhere}`}
        </p>
        <p className="sr-only" role="status">
          {said}
        </p>
      </div>
      {field && !readOnly ? (
        <StepPanel
          key={field.id}
          title={field.name}
          icon={<DesktopIcon name={FIELD_ICONS[field.type]} />}
          onClose={() => {
            open(null);
            focusAfter.current = `[data-field-row="${field.id}"]`;
          }}
          {...(!inherited(field) && { onDelete: () => requestDelete(field) })}
        >
          {inherited(field) ? (
            <>
              <div className="flow-panel-section">
                <span>{TYPE_LABELS[field.type]} · Workspace</span>
                <small>Name, type and options belong to the Workspace.</small>
                {openWorkspace && (
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => openWorkspace(field.id)}
                  >
                    Edit Workspace field
                    <DesktopIcon name="ChevronRight" data-icon="inline-end" />
                  </Button>
                )}
              </div>
              {field.options.length > 0 && (
                <div className="flow-panel-section">
                  <span>Options</span>
                  {field.options.map((option) => (
                    <span
                      key={option.id}
                      className="flex min-w-0 items-center gap-2"
                    >
                      <ShownValue
                        shown={{
                          id: field.id,
                          name: field.name,
                          type: "single",
                          value: option,
                        }}
                      />
                    </span>
                  ))}
                </div>
              )}
              {!isExcluded && (
                <>
                  <p className="flow-panel-note">Placement in {owner}</p>
                  <FieldPlacement
                    field={field}
                    types={types}
                    keptSample={keptSample(field)}
                    onEdit={(edit) =>
                      void change(() => client.edit(projectId, field.id, edit))
                    }
                  />
                </>
              )}
              <div className="flow-panel-section">
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() =>
                    isExcluded ? bringBack(field) : remove(field)
                  }
                >
                  {isExcluded
                    ? `Bring back in ${owner}`
                    : `Leave out of ${owner}`}
                </Button>
                <small>
                  Tickets keep their values. You can still filter and sort by
                  this field in All tickets.
                </small>
              </div>
            </>
          ) : (
            <FieldSettings
              field={field}
              project={project}
              projects={projects}
              types={types}
              keptSample={keptSample(field)}
              isNew={fresh === field.id}
              confirmation={
                confirmation?.id === field.id ? confirmation : undefined
              }
              deleting={deleting}
              onDismissConfirmation={() => setConfirmation(undefined)}
              onRequestDelete={() => requestDelete(field)}
              onPromote={() =>
                save(async () => {
                  if (!project) return;
                  const promoted = await client.promote(project.id, field.id);
                  line.show({
                    message: `${promoted.name} is now a Workspace field.`,
                  });
                })
              }
              onEdit={(edit) =>
                save(() => client.edit(projectId, field.id, edit))
              }
              onDelete={() => remove(field, project)}
              onAddOption={(name, color) =>
                save(() => client.addOption(projectId, field.id, name, color))
              }
              onEditOption={(option, edit) =>
                save(() => client.editOption(projectId, field.id, option, edit))
              }
              onRemoveOption={(option) => removeOption(field, option)}
              onMoveOption={
                !project
                  ? (option, beside, direction) =>
                      void change(() =>
                        client.moveWorkspaceOption(field.id, option, {
                          [direction]: beside,
                        }),
                      )
                  : undefined
              }
              onUse={(other, used) =>
                used
                  ? void change(async () => {
                      await client.addExisting(other.id, field.id);
                    })
                  : remove(field, other)
              }
            />
          )}
        </StepPanel>
      ) : (
        !readOnly && (
          <aside className="flow-panel wf-palette" aria-label="Add a field">
            <div className="flow-panel-head">
              <h3>Add a field</h3>
            </div>
            <div className="flow-panel-section">
              <div className="wf-types">
                {TYPES.map((type) => {
                  const taken =
                    type === "agent" &&
                    fields.some(
                      (item) => item.type === "agent" && !inherited(item),
                    );
                  return (
                    <button
                      key={type}
                      type="button"
                      className="wf-type"
                      disabled={taken}
                      data-lifted={drag?.type === type || undefined}
                      onPointerDown={(event) => grab(event, { type }, -1)}
                      onClick={() => add(type)}
                    >
                      <span>
                        <DesktopIcon name={FIELD_ICONS[type]} size={14} />
                        {TYPE_LABELS[type]}
                      </span>
                      <small>
                        {taken ? (
                          "Already here"
                        ) : (
                          <ShownValue
                            plain
                            shown={
                              type === "agent"
                                ? { type, agent }
                                : ({
                                    id: type,
                                    name: "",
                                    type,
                                    value: TILES[type as keyof typeof TILES],
                                  } as FieldValue)
                            }
                          />
                        )}
                      </small>
                    </button>
                  );
                })}
              </div>
            </div>
            {shared.length > 0 && (
              <div className="flow-panel-section">
                <span>From another Project</span>
                {shared.map(({ item, from }) => (
                  <button
                    key={item.id}
                    type="button"
                    className="wf-shared"
                    onClick={() => reuse(item.id)}
                  >
                    <DesktopIcon name={FIELD_ICONS[item.type]} size={14} />
                    <span>{item.name}</span>
                    <small>{from}</small>
                  </button>
                ))}
              </div>
            )}
          </aside>
        )
      )}
      {drag?.out && (
        <span
          className="wf-ghost"
          style={{ transform: `translate(${drag.x}px, ${drag.y}px)` }}
        >
          <DesktopIcon
            name={FIELD_ICONS[drag.type ?? carried!.type]}
            size={14}
          />
          {carried?.name ?? TYPE_LABELS[drag.type!]}
        </span>
      )}
    </div>
  );
}
