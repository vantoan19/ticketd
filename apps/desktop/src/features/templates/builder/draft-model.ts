/**
 * A template being built, as the builder holds it: the file's own entries, with
 * an ID on each part so that a rename keeps the selection and the lines. The
 * IDs never leave the window; `writeDraft` gives the file core reads.
 */
import type { Agent } from "@/features/agents/client";
import type { Step } from "@/features/workflow/steps";
import type { WorkflowRoutes } from "@/features/workflow/workflow-routes";
import {
  NEEDS_INFO_STATUS_ID,
  type Outcome,
  type StepWho,
} from "@/lib/api/workflow-contract";
import type { TicketTagColor } from "@/lib/api/ticket-tag-groups";
import type { FieldType } from "@/lib/api/client";
import type { TicketStatus } from "@/lib/statuses";

export type Way = "on" | "back" | "pause" | "end";
const WAYS: readonly Way[] = ["on", "back", "pause", "end"];

export type Who =
  | "you"
  | "holder"
  | "nobody"
  | {
      agent: string;
      starts?: "manual" | "automatic";
      access?: "read" | "check" | "edit";
      says?: string;
    };

/** `to` is a step's ID, `needs_info`, `duplicate`, or `?Name` for a step that is not there. */
export type DraftOutcome = { id: string; name: string; way: Way; to: string };

export type DraftStep = {
  id: string;
  name: string;
  kind: TicketStatus;
  start?: boolean;
  default?: boolean;
  color?: TicketTagColor;
  about?: string;
  who?: Who;
  always_asks?: boolean;
  only_outcomes?: boolean;
  outcomes: DraftOutcome[];
};

export type DraftWorkflow = {
  id: string;
  name: string;
  about?: string;
  steps: DraftStep[];
};

export type DraftType = {
  id: string;
  name: string;
  about?: string;
  icon?: string;
  color?: TicketTagColor;
  workflow?: string;
  agent?: string;
  fields?: string[];
  starting_description?: string;
};

export type DraftField = {
  id: string;
  name: string;
  type: FieldType;
  /** Option name to color, in order. */
  options: { id: string; name: string; color: TicketTagColor }[];
  on_cards?: boolean;
};

export type DraftTag = {
  id: string;
  name: string;
  color?: TicketTagColor;
  one_of?: string;
};

export type DraftInstruction = {
  id: string;
  name: string;
  read_for?: string;
  body: string;
};

export type DraftAgent = {
  id: string;
  name: string;
  role: string;
  picture?: string;
  runs_with: string;
  instructions: string;
};

export type ExampleValue = string | number | boolean | string[];

export type DraftExample = {
  type?: string;
  title: string;
  ask?: string;
  fields?: Record<string, ExampleValue>;
  tags?: string[];
  [kept: string]: unknown;
};

export type Draft = {
  /** Entries the builder does not edit, kept as they were read. */
  head: Record<string, unknown>;
  name: string;
  types: DraftType[];
  workflows: DraftWorkflow[];
  fields: DraftField[];
  tags: DraftTag[];
  instructions: DraftInstruction[];
  agents: DraftAgent[];
  examples: DraftExample[];
};

export const EVERY_TICKET = "every ticket";

const id = () => crypto.randomUUID();
export const same = (a: string, b: string) =>
  a.trim().toLowerCase() === b.trim().toLowerCase();

/** The first of `base`, `base 2`, `base 3` that no part has yet. */
export function freeName(base: string, taken: readonly { name: string }[]) {
  let name = base;
  for (let n = 2; taken.some((part) => same(part.name, name)); n += 1)
    name = `${base} ${n}`;
  return name;
}

type FileStep = Omit<DraftStep, "id" | "outcomes"> &
  Partial<Record<Way, Record<string, string>>>;
type FileWorkflow = { name: string; about?: string; steps: FileStep[] };
type FileField = Omit<DraftField, "id" | "options"> & {
  options?: Record<string, TicketTagColor>;
};
type File = Record<string, unknown> & {
  name?: string;
  types?: Omit<DraftType, "id">[];
  workflows?: FileWorkflow[];
  fields?: FileField[];
  tags?: Omit<DraftTag, "id">[];
  instructions?: Omit<DraftInstruction, "id">[];
  agents?: Omit<DraftAgent, "id">[];
  examples?: DraftExample[];
};

function readStep(step: FileStep, ids: ReadonlyMap<string, string>): DraftStep {
  const { on, back, pause, end, ...rest } = step;
  const groups = { on, back, pause, end };
  return {
    ...rest,
    id: ids.get(step.name.toLowerCase()) ?? id(),
    outcomes: WAYS.flatMap((way) =>
      Object.entries(groups[way] ?? {}).map(([name, target]) => {
        const to = same(target, "Needs info")
          ? "needs_info"
          : same(target, "Duplicate")
            ? "duplicate"
            : (ids.get(target.toLowerCase()) ?? `?${target}`);
        return { id: id(), name, way, to };
      }),
    ),
  };
}

export function readDraft(text: string): Draft {
  const {
    name = "",
    types = [],
    workflows = [],
    fields = [],
    tags = [],
    instructions = [],
    agents = [],
    examples = [],
    ...head
  } = JSON.parse(text) as File;
  const withId = <T>(part: T) => ({ ...part, id: id() });
  return {
    head,
    name,
    types: types.map(withId),
    workflows: workflows.map((workflow) => {
      // Outcomes name their step, so every step needs its ID before any is read.
      const ids = new Map(
        workflow.steps.map((step) => [step.name.toLowerCase(), id()]),
      );
      return {
        ...workflow,
        id: id(),
        steps: workflow.steps.map((step) => readStep(step, ids)),
      };
    }),
    fields: fields.map(({ options, ...field }) => ({
      ...field,
      id: id(),
      options: Object.entries(options ?? {}).map(([name, color]) => ({
        id: id(),
        name,
        color,
      })),
    })),
    tags: tags.map(withId),
    instructions: instructions.map(withId),
    agents: agents.map(withId),
    examples,
  };
}

/** The part without the ID the window gave it. */
function plain<T extends { id: string }>(part: T): Omit<T, "id"> {
  const copy: Partial<T> = { ...part };
  delete copy.id;
  return copy as Omit<T, "id">;
}

function writeStep(step: DraftStep, steps: readonly DraftStep[]): FileStep {
  const { outcomes, ...rest } = plain(step);
  const groups: Partial<Record<Way, Record<string, string>>> = {};
  for (const outcome of outcomes) {
    const target =
      outcome.to === "needs_info"
        ? "Needs info"
        : outcome.to === "duplicate"
          ? "Duplicate"
          : outcome.to.startsWith("?")
            ? outcome.to.slice(1)
            : (steps.find((one) => one.id === outcome.to)?.name ?? "");
    (groups[outcome.way] ??= {})[outcome.name] = target;
  }
  return { ...rest, ...groups };
}

/** The draft's file. Empty lists and unset entries are left out, as core writes it. */
export function writeDraft(draft: Draft): string {
  const list = <T>(items: T[]) => (items.length ? items : undefined);
  return JSON.stringify({
    ...draft.head,
    name: draft.name,
    types: list(draft.types.map(plain)),
    workflows: list(
      draft.workflows.map(({ steps, ...workflow }) => ({
        ...plain(workflow),
        steps: steps.map((step) => writeStep(step, steps)),
      })),
    ),
    fields: list(
      draft.fields.map(({ options, ...field }) => ({
        ...plain(field),
        ...(options.length && {
          options: Object.fromEntries(
            options.map(({ name, color }) => [name, color]),
          ),
        }),
      })),
    ),
    tags: list(draft.tags.map(plain)),
    instructions: list(draft.instructions.map(plain)),
    agents: list(draft.agents.map(plain)),
    examples: list(draft.examples),
  });
}

/** A file from nothing, which core reads as an unfinished template. */
export const blankFile = (name = "New template") =>
  JSON.stringify({
    ticketd: "template",
    format: 1,
    name,
    version: 1,
    author: "Not given",
  });

/* Views for the editors that Settings has. */

export function editorSteps(
  workflow: DraftWorkflow,
  agents: readonly DraftAgent[],
): Step[] {
  return workflow.steps.map((step) => ({
    id: step.id,
    key: step.id,
    name: step.name,
    kind: step.kind,
    color: step.color ?? "neutral",
    default: !!step.default,
    tickets: 0,
    only_outcomes: !!step.only_outcomes,
    ...(step.who !== undefined && { who: editorWho(step, agents)! }),
    ...(step.about !== undefined && { about: step.about }),
    ...(step.always_asks !== undefined && { always_asks: step.always_asks }),
    outcomes: step.outcomes.map(({ id, name, to }) => ({
      id,
      name,
      to:
        to === "needs_info" || to === "duplicate"
          ? { kind: to }
          : { kind: "step" as const, id: to },
    })),
  }));
}

export function editorWho(
  step: DraftStep,
  agents: readonly DraftAgent[],
): StepWho | undefined {
  const who = step.who;
  if (who === undefined) return undefined;
  if (typeof who === "string") return { kind: who };
  return {
    kind: "agent",
    agent:
      agents.find(({ name }) => same(name, who.agent))?.id ?? `?${who.agent}`,
    starts: who.starts === "automatic" ? "by_itself" : "by_hand",
    access: who.access ?? "read",
  };
}

export function editorAgents(agents: readonly DraftAgent[]): Agent[] {
  return agents.map((agent) => ({
    id: agent.id,
    name: agent.name,
    handle: agent.name,
    handle_ambiguous: false,
    avatar: agent.picture ?? "",
    description: agent.role,
    instructions: agent.instructions,
    preferences: "",
    runs_with: { harness: agent.runs_with, model: null },
    advisers: [],
  }));
}

export function editorRoutes(steps: readonly Step[]): WorkflowRoutes {
  return Object.fromEntries(
    steps.map((step, index) => [
      step.key,
      (step.outcomes ?? []).flatMap((outcome) => {
        const to = outcome.to;
        if (to.kind === "needs_info")
          return {
            outcome: outcome.id,
            name: outcome.name,
            way: "pause" as const,
            instead: false,
            to: {
              id: NEEDS_INFO_STATUS_ID,
              name: "Needs info",
              kind: "Todo" as const,
              color: "orange" as const,
            },
          };
        if (to.kind === "duplicate")
          return {
            outcome: outcome.id,
            name: outcome.name,
            way: "end" as const,
            instead: false,
            to: {
              id: "duplicate",
              name: "Duplicate",
              kind: "Duplicate" as const,
              color: "neutral" as const,
            },
          };
        const at = steps.findIndex(({ key }) => key === to.id);
        const target = steps[at];
        if (!target) return [];
        return {
          outcome: outcome.id,
          name: outcome.name,
          way: at < index ? ("back" as const) : ("on" as const),
          instead: false,
          to: {
            id: target.key,
            name: target.name,
            kind: target.kind,
            color: target.color,
          },
        };
      }),
    ]),
  );
}

const wayTo = (to: string, steps: readonly DraftStep[], from: number): Way => {
  if (to === "needs_info") return "pause";
  if (to === "duplicate") return "end";
  const at = steps.findIndex((step) => step.id === to);
  return at >= 0 && at < from ? "back" : "on";
};

/** Takes the outcomes the editor gives back; one that keeps its way keeps its group. */
export function applyOutcomes(
  workflow: DraftWorkflow,
  stepId: string,
  outcomes: readonly Outcome[],
) {
  const at = workflow.steps.findIndex((step) => step.id === stepId);
  const step = workflow.steps[at];
  if (!step) return;
  step.outcomes = outcomes.map((outcome) => {
    const to = outcome.to.kind === "step" ? outcome.to.id : outcome.to.kind;
    const before = step.outcomes.find((one) => one.id === outcome.id);
    return {
      id: outcome.id,
      name: outcome.name.trim(),
      to,
      way: before?.to === to ? before.way : wayTo(to, workflow.steps, at),
    };
  });
}

/** After steps moved, a way to an earlier step is a way back again. */
export function settleWays(workflow: DraftWorkflow) {
  workflow.steps.forEach((step, at) => {
    for (const outcome of step.outcomes)
      if (outcome.way === "on" || outcome.way === "back")
        outcome.way = wayTo(outcome.to, workflow.steps, at);
  });
}

/* Renames, which follow every place that names the part. */

export function renameType(draft: Draft, type: DraftType, name: string) {
  for (const example of draft.examples)
    if (example.type && same(example.type, type.name)) example.type = name;
  for (const instruction of draft.instructions)
    if (instruction.read_for && same(instruction.read_for, type.name))
      instruction.read_for = name;
  type.name = name;
}

export function renameWorkflow(
  draft: Draft,
  workflow: DraftWorkflow,
  name: string,
) {
  for (const type of draft.types)
    if (type.workflow && same(type.workflow, workflow.name))
      type.workflow = name;
  workflow.name = name;
}

export function renameField(draft: Draft, field: DraftField, name: string) {
  for (const type of draft.types)
    if (type.fields)
      type.fields = type.fields.map((one) =>
        same(one, field.name) ? name : one,
      );
  for (const example of draft.examples)
    if (example.fields)
      example.fields = Object.fromEntries(
        Object.entries(example.fields).map(([key, value]) => [
          same(key, field.name) ? name : key,
          value,
        ]),
      );
  field.name = name;
}

export function renameOption(
  draft: Draft,
  field: DraftField,
  option: DraftField["options"][number],
  name: string,
) {
  for (const example of draft.examples)
    for (const [key, value] of Object.entries(example.fields ?? {}))
      if (same(key, field.name))
        example.fields![key] = Array.isArray(value)
          ? value.map((one) => (same(one, option.name) ? name : one))
          : value === option.name
            ? name
            : value;
  option.name = name;
}

export function renameAgent(draft: Draft, agent: DraftAgent, name: string) {
  for (const type of draft.types)
    if (type.agent && same(type.agent, agent.name)) type.agent = name;
  for (const workflow of draft.workflows)
    for (const step of workflow.steps)
      if (typeof step.who === "object" && same(step.who.agent, agent.name))
        step.who.agent = name;
  agent.name = name;
}

export function renameTag(draft: Draft, tag: DraftTag, name: string) {
  for (const example of draft.examples)
    if (example.tags)
      example.tags = example.tags.map((one) =>
        same(one, tag.name) ? name : one,
      );
  tag.name = name;
}

/* Taking parts out. */

export function removeField(draft: Draft, field: DraftField) {
  draft.fields = draft.fields.filter(({ id }) => id !== field.id);
  for (const type of draft.types)
    if (type.fields)
      type.fields = type.fields.filter((one) => !same(one, field.name));
  for (const example of draft.examples)
    if (example.fields)
      example.fields = Object.fromEntries(
        Object.entries(example.fields).filter(
          ([key]) => !same(key, field.name),
        ),
      );
}

export function removeAgent(draft: Draft, agent: DraftAgent) {
  draft.agents = draft.agents.filter(({ id }) => id !== agent.id);
  for (const type of draft.types)
    if (type.agent && same(type.agent, agent.name)) delete type.agent;
  for (const workflow of draft.workflows)
    for (const step of workflow.steps)
      if (typeof step.who === "object" && same(step.who.agent, agent.name))
        step.who = "you";
}

export function removeStep(workflow: DraftWorkflow, stepId: string) {
  workflow.steps = workflow.steps.filter((step) => step.id !== stepId);
  for (const step of workflow.steps)
    step.outcomes = step.outcomes.filter(({ to }) => to !== stepId);
  settleWays(workflow);
}

/** Takes a type out, with the Workflow that no other type follows. */
export function removeType(draft: Draft, type: DraftType) {
  draft.types = draft.types.filter(({ id }) => id !== type.id);
  const used = (name: string) =>
    draft.types.some((one) => one.workflow && same(one.workflow, name));
  if (type.workflow && !used(type.workflow))
    draft.workflows = draft.workflows.filter(
      ({ name }) => !same(name, type.workflow!),
    );
  draft.examples = draft.examples.filter(
    (example) => !example.type || !same(example.type, type.name),
  );
  draft.instructions = draft.instructions.filter(
    (one) => !one.read_for || !same(one.read_for, type.name),
  );
}

/* Adding parts. */

const plainWorkflow = (name: string): DraftWorkflow => {
  const done = id();
  const doing = id();
  return {
    id: id(),
    name,
    steps: [
      {
        id: id(),
        name: "To do",
        kind: "Todo",
        start: true,
        who: "you",
        outcomes: [{ id: id(), name: "Started", way: "on", to: doing }],
      },
      {
        id: doing,
        name: "Doing",
        kind: "In progress",
        who: "you",
        outcomes: [{ id: id(), name: "Finished", way: "on", to: done }],
      },
      { id: done, name: "Done", kind: "Done", who: "nobody", outcomes: [] },
    ],
  };
};

export function addWorkflow(draft: Draft, base: string) {
  const workflow = plainWorkflow(freeName(base, draft.workflows));
  draft.workflows.push(workflow);
  return workflow;
}

export function addType(draft: Draft) {
  const name = freeName("New type", draft.types);
  const workflow = addWorkflow(draft, `${name} workflow`);
  const type: DraftType = {
    id: id(),
    name,
    color: "neutral",
    workflow: workflow.name,
  };
  draft.types.push(type);
  return type;
}

export function addAgent(draft: Draft) {
  const agent: DraftAgent = {
    id: id(),
    name: freeName("New Agent", draft.agents),
    role: "",
    runs_with: "claude-code",
    instructions: "",
  };
  draft.agents.push(agent);
  return agent;
}

export function addInstruction(draft: Draft, type: DraftType | undefined) {
  const instruction: DraftInstruction = {
    id: id(),
    name: freeName("Instruction", draft.instructions),
    read_for: type?.name ?? EVERY_TICKET,
    body: "",
  };
  draft.instructions.push(instruction);
  return instruction;
}

/** Brings in what `from` has that the draft has no part of the same name for. */
export function addParts(draft: Draft, from: Draft) {
  const add = <T extends { name: string }>(into: T[], parts: readonly T[]) => {
    for (const part of parts)
      if (!into.some((one) => same(one.name, part.name))) into.push(part);
  };
  add(draft.types, from.types);
  add(draft.workflows, from.workflows);
  add(draft.fields, from.fields);
  add(draft.tags, from.tags);
  add(draft.instructions, from.instructions);
  add(draft.agents, from.agents);
}

/** The draft's file as the window writes it, to compare two of them. */
export const plainFile = (file: string) => writeDraft(readDraft(file));

/**
 * `next`, read anew from a file, with the IDs `previous` gave the parts of the
 * same name, so that the open panel and the drawn lines stay where they are.
 */
export function keepIds(previous: Draft, next: Draft): Draft {
  const carryIds = <T extends { id: string; name: string }>(
    from: readonly T[],
    to: T[],
    inside?: (before: T, after: T) => void,
  ) => {
    for (const part of to) {
      const before = from.find((one) => same(one.name, part.name));
      if (!before) continue;
      part.id = before.id;
      inside?.(before, part);
    }
  };
  carryIds(previous.types, next.types);
  carryIds(previous.fields, next.fields, (before, after) =>
    carryIds(before.options, after.options),
  );
  carryIds(previous.tags, next.tags);
  carryIds(previous.instructions, next.instructions);
  carryIds(previous.agents, next.agents);
  carryIds(previous.workflows, next.workflows, (before, after) => {
    const ids = new Map(after.steps.map((step) => [step.id, step.id]));
    for (const step of after.steps) {
      const old = before.steps.find((one) => same(one.name, step.name));
      if (old) ids.set(step.id, old.id);
    }
    for (const step of after.steps) {
      const old = before.steps.find((one) => same(one.name, step.name));
      step.id = ids.get(step.id)!;
      for (const outcome of step.outcomes) {
        outcome.to = ids.get(outcome.to) ?? outcome.to;
        const kept = old?.outcomes.find((one) => same(one.name, outcome.name));
        if (kept) outcome.id = kept.id;
      }
    }
  });
  return next;
}
