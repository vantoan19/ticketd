export type Entry = {
  id: string;
  type: string;
  name: string;
  title: string;
  importPath: string;
  componentPath?: string;
  tags: string[];
};

const excluded = [
  "counterexample",
  "experimental",
  "deprecated",
  "removed",
  "draft",
];

export function approved(entry: Entry) {
  return (
    entry.type === "story" &&
    entry.tags.includes("canonical") &&
    entry.tags.includes("manifest") &&
    !excluded.some((tag) => entry.tags.includes(tag))
  );
}

const aliases: Record<string, string> = {
  multiple: "multi",
  multiselect: "multi select",
  searchable: "search",
  find: "search",
  choices: "choice",
  picker: "choice",
  remove: "delete",
  removal: "delete",
  deleting: "delete",
  editors: "editor",
  modal: "dialog",
  submit: "save",
  approvals: "approval",
  approve: "approval",
  retrying: "retry",
  reorder: "reordering",
  resizing: "resize",
  dragging: "drag",
};
const ignore = new Set([
  "a",
  "an",
  "the",
  "to",
  "for",
  "with",
  "in",
  "and",
  "how",
  "do",
  "i",
]);
function words(text: string) {
  return text
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter((word) => word && !ignore.has(word))
    .flatMap((word) =>
      Object.hasOwn(aliases, word) ? aliases[word]!.split(" ") : [word],
    );
}

export function sourcePath(path: string) {
  return new URL(
    path.replaceAll("\\", "/"),
    "https://local/apps/design-system/",
  ).pathname.slice(1);
}

function guidance(title: string) {
  if (title.startsWith("Foundations/")) return "docs/design/foundations.md";
  if (
    title.startsWith("Components/") ||
    title.startsWith("Product Components/")
  )
    return "docs/design/components.md";
  return "docs/design/layout-and-motion.md";
}

export function recommendations(entries: Entry[], query: string) {
  const search = words(query);
  const docs = new Map(
    entries
      .filter((entry) => entry.type === "docs")
      .map((entry) => [entry.title, entry.id]),
  );
  return entries
    .filter(approved)
    .flatMap(({ id, name, title, tags, importPath, componentPath }) => {
      const intents = tags
        .filter((tag) => tag.startsWith("intent-"))
        .map((tag) => tag.slice(7).replaceAll("-", " "));
      const story = sourcePath(importPath);
      const component = componentPath
        ? sourcePath(componentPath)
        : story.startsWith("apps/desktop/")
          ? story.replace(".stories.tsx", ".tsx")
          : undefined;
      const terms = [
        ...title.split("/"),
        name,
        ...intents,
        component
          ?.split("/")
          .pop()
          ?.replace(/\.[^.]+$/, "") ?? "",
      ].filter(Boolean);
      const termsAsWords = terms.map(words);
      const all = termsAsWords.flat();
      if (!search.every((token) => all.some((word) => word.startsWith(token))))
        return [];
      const exact = termsAsWords.some(
        (term) => term.join(" ") === search.join(" "),
      );
      const score = exact
        ? 2
        : search.every((token) => all.includes(token))
          ? 1
          : 0;
      const doc = docs.get(title);
      return [
        {
          score,
          result: {
            id,
            title,
            name,
            status: "canonical" as const,
            intents,
            description: intents.length ? intents.join(" · ") : name,
            url: "http://127.0.0.1:6006/?path=/story/" + id,
            docs: doc ? "http://127.0.0.1:6006/?path=/docs/" + doc : undefined,
            story,
            component,
            guidance: guidance(title),
          },
        },
      ];
    })
    .sort((a, b) => b.score - a.score || a.result.id.localeCompare(b.result.id))
    .map(({ result }) => result);
}
