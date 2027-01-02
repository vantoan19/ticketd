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
        // An Agent arrives reading only, so its row says so.
        added:
          part === "agents" && added.length
            ? `${words.format(added)}, read-only`
            : words.format(added),
        yours: yours.length ? `You have ${words.format(yours)}` : "",
        have: yours,
        count: added.length,
      },
    ];
  });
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

/** What the template holds that will not work here, in core's words. */
export function cannotWork(preview: TemplatePreview) {
  // One line for each reason: a reason can hold for every Step of a Workflow.
  const reasons = new Map<string, Set<string>>();
  for (const { name, detail } of preview.unavailable) {
    const reason = typeof detail === "string" ? detail : "Can’t be added";
    reasons.set(reason, (reasons.get(reason) ?? new Set()).add(name));
  }
  const rest = [...reasons].map(([reason, who]) =>
    who.size > 3 ? reason : `${words.format(who)}: ${reason}`,
  );
  return rest;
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
