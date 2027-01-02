import type { TemplateChoice, TemplatePart, TemplatePreview } from "./api";
import type { Template } from "./template-file";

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
];

export type DialogRow = {
  part: TemplatePart;
  label: string;
  added: string;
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
    if (!added.length && !notes.length) return [];
    return [{ part, label, added: words.format(added), notes }];
  });
}

/** What will not work in one part, said in its row. */
function limitNotes(preview: TemplatePreview, part: TemplatePart) {
  const limited = names(preview.unavailable, part);
  if (!limited.length) return [];
  if (part === "workflows") return ["Step descriptions aren’t added yet."];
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
    ? "Agents aren’t added yet, so their steps have nobody."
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
