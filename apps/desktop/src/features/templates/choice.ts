import type { TemplateChoice, TemplatePart, TemplatePreview } from "./api";
import { automationsOf, type Template } from "./template-file";

export const emptyChoice = (
  without: readonly TemplatePart[] = [],
): TemplateChoice => ({
  project: null,
  without: [...without],
  take: [],
  rename_fields: {},
});

const words = new Intl.ListFormat("en-US", { type: "conjunction" });

const names = (entries: TemplatePreview["added"], part: TemplatePart) => [
  ...new Set(
    entries.filter((entry) => entry.part === part).map((entry) => entry.name),
  ),
];

export const PARTS: { part: TemplatePart; label: string }[] = [
  { part: "types", label: "Ticket types" },
  { part: "workflows", label: "Workflows" },
  { part: "fields", label: "Fields" },
  { part: "tags", label: "Tags" },
  { part: "instructions", label: "Instructions" },
  { part: "agents", label: "Agents" },
  { part: "automations", label: "Automations" },
];

export type DialogRow = {
  part: TemplatePart;
  label: string;
  added: string;
  /** The new ones, by name. */
  names?: string[];
  /** What you have already, and what will not work: a few plain words each. */
  notes: string[];
};

/** For each part: what is new, and what has a name already used here. */
export function dialogRows(preview: TemplatePreview, template: Template) {
  const types = template.data.types.map(({ name }) => name);
  return PARTS.flatMap(({ part, label }): DialogRow[] => {
    // A type that takes a Workflow is both: it is listed as one you have.
    const yours = names(preview.existing, part);
    let added = names(preview.added, part).filter(
      (name) => !yours.includes(name),
    );
    // A note for every type is said once, not as a second list of types.
    if (part === "instructions") {
      // Words for every ticket that only this template's types will read.
      const carried = new Set(
        preview.added
          .filter(
            ({ detail }) =>
              (detail as { ticket_types?: unknown } | null)?.ticket_types,
          )
          .map(({ name }) => name),
      );
      added = [
        ...added.filter((name) => !carried.has(name)),
        ...added
          .filter((name) => carried.has(name))
          .map((name) => `${name} for the new types`),
      ];
      const each = added.filter((name) => types.includes(name));
      if (each.length > 2)
        added = [
          ...added.filter((name) => !types.includes(name)),
          "one for each type",
        ];
    }
    const notes = [
      ...(yours.length ? [`You have ${words.format(yours)}`] : []),
      ...limitNotes(preview, part),
    ];
    if (part === "automations") {
      const starts = automationRows(preview, template);
      return starts
        ? [{ part, label, added: `${starts}, all switched off`, notes: [] }]
        : [];
    }
    if (!added.length && !notes.length) return [];
    // An Agent arrives reading only, so its row says so.
    const listed =
      part === "agents" && added.length
        ? `${words.format(added)}, read-only`
        : words.format(added);
    return [{ part, label, added: listed, names: added, notes }];
  });
}

/** The steps that will be able to start an Agent by themselves. */
function automationRows(preview: TemplatePreview, template: Template) {
  const out = preview.omitted ?? [];
  if (
    (["automations", "agents", "workflows"] as const).some((part) =>
      out.includes(part),
    )
  )
    return 0;
  const flows = names(preview.added, "workflows");
  return automationsOf(template.data).filter(({ workflow }) =>
    flows.includes(workflow),
  ).length;
}

/** The one line for the Agents that can't work yet; null when all of them can. */
export function agentNeedsLine(needs: TemplatePreview["needs"]) {
  const lines = (needs ?? []).flatMap(({ kind, name, agents, checked }) => {
    if (!agents.length) return [];
    const who = words.format(agents);
    if (kind === "app")
      return [`${who} can’t work until ${appName(name)} is set up here.`];
    return checked ? [`${who} can’t use ${name} until it’s connected.`] : [];
  });
  return lines.length ? lines.join(" ") : null;
}

const APPS: Record<string, string> = {
  "claude-code": "Claude Code",
  codex: "Codex",
  antigravity: "Antigravity",
};

export const appName = (key: string) => APPS[key] ?? key;

/** What will not work in one part, said in its row. */
function limitNotes(preview: TemplatePreview, part: TemplatePart) {
  const limited = names(preview.unavailable, part);
  if (!limited.length) return [];
  if (part === "types") return ["The new ones follow Everyday."];
  if (part === "fields") return ["Your types keep their own fields."];
  if (part === "instructions") {
    const topics = keptTopics(preview);
    const kept = [...names(preview.existing, "types"), ...topics];
    return kept.length
      ? [
          `Your ${words.format(kept)} ${kept.length === 1 && !topics.length ? "keeps its" : "keep their"} own text.`,
        ]
      : ["Some aren’t attached to a type."];
  }
  return [];
}

/** The topics that already hold text here, as "instructions for evidence". */
const keptTopics = (preview: TemplatePreview) => [
  ...new Set(
    preview.unavailable.flatMap(({ detail }) => {
      const title = (detail as { title?: unknown } | null)?.title;
      return typeof title === "string"
        ? [title.charAt(0).toLowerCase() + title.slice(1)]
        : [];
    }),
  ),
];

/** The one line for what stays empty; core's words are for the command line. */
export function cannotWork(preview: TemplatePreview) {
  return preview.unavailable.some(({ part }) => part === "agents")
    ? "Agents are left out, so their steps have nobody."
    : null;
}

/** The template's field that a conflict is about, by the name shown for it. */
export function renamedField(
  template: Template,
  choice: TemplateChoice,
  shown: string,
) {
  return template.data.fields.find(
    ({ name }) =>
      (choice.rename_fields[name.toLowerCase()] ?? name).toLowerCase() ===
      shown.toLowerCase(),
  )?.name;
}

/**
 * Which workflow types follow in the Project a template was added to, and everywhere
 * else. Said from what the dialog already knew, so the ready page never moves for it.
 * Null where both are the same.
 */
export function followsLine(
  template: Template,
  project: string,
  added: readonly string[],
  taken: readonly { name: string; elsewhere: string }[],
) {
  const follows = [
    // A new type follows Everyday outside the Project.
    ...added.map((name) => ({ name, elsewhere: "Everyday" })),
    ...taken,
  ].flatMap(({ name, elsewhere }) => {
    const here = template.data.types.find(
      (type) => type.name.toLowerCase() === name.toLowerCase(),
    )?.workflow;
    return here && here !== elsewhere ? [{ name, here, elsewhere }] : [];
  });
  if (!follows.length) return null;
  const groups = new Map<string, typeof follows>();
  for (const one of follows) {
    const key = JSON.stringify([one.here, one.elsewhere]);
    groups.set(key, [...(groups.get(key) ?? []), one]);
  }
  const only = groups.size === 1 && taken.length === 0;
  const fresh = added.length
    ? `${words.format(added)} ${added.length === 1 ? "is a new type" : "are new types"} for everyone. `
    : "";
  return (
    fresh +
    [...groups.values()]
      .map((group) => {
        const { here, elsewhere } = group[0]!;
        const one = group.length === 1;
        // The types were just named, unless they go different ways.
        const who = only
          ? ` ${one ? "it follows" : "they follow"}`
          : `, ${words.format(group.map(({ name }) => name))} ${one ? "follows" : "follow"}`;
        return `In ${project}${who} ${here}, everywhere else ${elsewhere}.`;
      })
      .join(" ")
  );
}
