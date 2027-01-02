import { g, type Infer } from "@/lib/wire-guard";

// The parts of a template file (format 1) that the app shows. Core reads and
// validates the same text before anything is previewed or added.

const color = g.enum([
  "neutral",
  "red",
  "orange",
  "yellow",
  "green",
  "teal",
  "purple",
]);

const who = g.union([
  g.enum(["you", "holder", "nobody"]),
  g.object({
    agent: g.string(),
    starts: g.enum(["manual", "automatic"]).optional(),
    says: g.string().optional(),
  }),
]);

const names = g.record(g.string(), g.string()).optional();

const step = g.object({
  name: g.string(),
  kind: g.string(),
  start: g.boolean().optional(),
  color: color.optional(),
  who: who.optional(),
  about: g.string().optional(),
  on: names,
  back: names,
  pause: names,
  end: names,
});

const schema = g.object({
  name: g.string(),
  author: g.string(),
  for: g.string().optional(),
  category: g.string().optional(),
  color: color.optional(),
  types: g
    .array(
      g.object({
        name: g.string(),
        about: g.string().optional(),
        icon: g.string().optional(),
        color: color.optional(),
        workflow: g.string().optional(),
        agent: g.string().optional(),
        fields: g.array(g.string()).default(() => []),
        starting_description: g.string().optional(),
      }),
    )
    .default(() => []),
  workflows: g
    .array(g.object({ name: g.string(), steps: g.array(step) }))
    .default(() => []),
  fields: g
    .array(
      g.object({
        name: g.string(),
        type: g.string(),
        options: g.record(g.string(), color).optional(),
      }),
    )
    .default(() => []),
  tags: g
    .array(
      g.object({
        name: g.string(),
        color: color.optional(),
        one_of: g.string().optional(),
      }),
    )
    .default(() => []),
  instructions: g
    .array(
      g.object({
        name: g.string(),
        read_for: g.string().optional(),
        body: g.string(),
      }),
    )
    .default(() => []),
  agents: g
    .array(
      g.object({
        name: g.string(),
        role: g.string(),
        picture: g.string().optional(),
        runs_with: g.string().default(""),
        instructions: g.string(),
      }),
    )
    .default(() => []),
  examples: g
    .array(
      g.object({
        type: g.string().optional(),
        title: g.string(),
        ask: g.string().optional(),
        fields: g.record(g.string(), g.unknown()).optional(),
        tags: g.array(g.string()).default(() => []),
        says: g.array(g.string()).default(() => []),
        result: g
          .object({
            lead: g.string(),
            text: g.string(),
            open: g.string().optional(),
            proof: g.string(),
          })
          .optional(),
      }),
    )
    .default(() => []),
});

export type TemplateData = Infer<typeof schema>;
export type TemplateStep = TemplateData["workflows"][number]["steps"][number];

/** A built-in template: its file text, which goes back to core unchanged. */
export type Template = {
  id: string;
  file: string;
  data: TemplateData;
};

export function templateId(name: string) {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");
}

export function readTemplate(file: string): Template {
  const data = schema.parse(JSON.parse(file));
  return { id: templateId(data.name), file, data };
}

/** The kinds of work a file names, and what their tabs say. */
export const CATEGORIES = [
  { value: "engineering", label: "Engineering" },
  { value: "design", label: "Product & design" },
  { value: "content", label: "Content" },
];

/** The kinds of work that have a template. */
export const categoriesOf = (templates: readonly Template[]) =>
  CATEGORIES.filter(({ value }) =>
    templates.some(({ data }) => data.category === value),
  );

export function workflowOf(template: Template, type: string | undefined) {
  const { types, workflows } = template.data;
  const name = types.find((entry) => entry.name === type)?.workflow;
  return workflows.find((entry) => entry.name === name) ?? workflows[0];
}

export function countParts({ data }: Template) {
  return {
    types: data.types.length,
    workflows: data.workflows.length,
    fields: data.fields.length,
    tags: data.tags.length,
    instructions: data.instructions.length,
    agents: data.agents.length,
    automations: automationsOf(data).length,
  };
}

/** Every step that can start an Agent by itself, and the types that reach it. */
export function automationsOf({ workflows, types }: TemplateData) {
  return workflows.flatMap((workflow) =>
    workflow.steps.flatMap((step) =>
      typeof step.who === "object" && step.who.starts === "automatic"
        ? [
            {
              workflow: workflow.name,
              step,
              agent: step.who.agent,
              types: types
                .filter((type) => type.workflow === workflow.name)
                .map(({ name }) => name),
            },
          ]
        : [],
    ),
  );
}

const agentNamed = (step: TemplateStep) =>
  typeof step.who === "object" ? step.who.agent : null;

/**
 * The Agent that has the ticket at one step: the step's own, or for a step of
 * "whoever has it" the last Agent before it.
 */
export function holderOf(
  steps: readonly TemplateStep[],
  at: number,
): string | null {
  const step = steps[at];
  if (!step) return null;
  const name = agentNamed(step);
  if (name || step.who !== "holder") return name;
  return steps.slice(0, at).map(agentNamed).filter(Boolean).at(-1) ?? null;
}
