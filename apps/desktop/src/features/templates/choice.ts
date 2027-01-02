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

/** For each part: what is new, and what has a name already used here. */
export function dialogRows(preview: TemplatePreview) {
  return PARTS.flatMap(({ part, label }) => {
    // A type that takes a Workflow is both: it is listed as one you have.
    const yours = names(preview.existing, part);
    const added = names(preview.added, part).filter(
      (name) => !yours.includes(name),
    );
    if (!added.length && !yours.length) return [];
    return [
      {
        part,
        label,
        added: words.format(added),
        yours: yours.length ? `You have ${words.format(yours)}` : "",
        have: yours,
        count: added.length,
      },
    ];
  });
}

/** What the template holds that will not work here, in core's words. */
export function cannotWork(preview: TemplatePreview) {
  const agents = names(preview.unavailable, "agents");
  // One line for each reason: a reason can hold for every Step of a Workflow.
  const reasons = new Map<string, Set<string>>();
  for (const { part, name, detail } of preview.unavailable) {
    if (part === "agents") continue;
    const reason = typeof detail === "string" ? detail : "Can’t be added";
    reasons.set(reason, (reasons.get(reason) ?? new Set()).add(name));
  }
  const rest = [...reasons].map(([reason, who]) =>
    who.size > 3 ? reason : `${words.format(who)}: ${reason}`,
  );
  return [
    ...(agents.length
      ? [
          "Agents aren’t added by this version of ticketd, so their steps have nobody yet.",
        ]
      : []),
    ...rest,
  ];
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
