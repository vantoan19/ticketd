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

type Family = {
  id: string | null;
  source: string | null;
  parts: string[];
  tests?: string[];
};
function componentKey(value: string) {
  return value.toLowerCase().replace(/[^a-z0-9]+/g, "");
}

export function recommendations(
  entries: Entry[],
  query: string,
  families: Family[] = [],
) {
  // Resolve exact public part names without adding family vocabulary to task matches.
  const key = componentKey(query);
  const family = families.find(
    (row) =>
      row.parts.some((name) => componentKey(name) === key) &&
      entries.some((entry) => entry.id === row.id && approved(entry)),
  );
  const partName = family?.parts.find((name) => componentKey(name) === key);
  const search = words(partName ?? query);
  const phrase = search.join(" ");
  // When lookup names a public part, prefer an approved story that explicitly
  // teaches that part and points to its production source over a usage example.
  const ownerExample = family?.source
    ? entries.find(
        (entry) =>
          approved(entry) &&
          entry.tags.includes("source:" + family.source) &&
          entry.tags.some(
            (tag) =>
              tag.startsWith("intent-") &&
              words(tag.slice(7)).join(" ") === phrase,
          ),
      )
    : undefined;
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
      const part = (ownerExample?.id ?? family?.id) === id ? family : null;
      const component =
        tags.find((tag) => tag.startsWith("source:"))?.slice(7) ??
        (componentPath
          ? sourcePath(componentPath)
          : story.startsWith("apps/desktop/")
            ? story.replace(".stories.tsx", ".tsx")
            : undefined);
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
      const matches = search.every((token) =>
        all.some((word) => word.startsWith(token)),
      );
      if (!part && !matches) return [];
      const exact = termsAsWords.some((term) => term.join(" ") === phrase);
      const score = part
        ? 3
        : exact
          ? 2
          : search.every((token) => all.includes(token))
            ? 1
            : 0;
      const doc = docs.get(title);
      const checks = [
        ...new Set([
          ...tags
            .filter((tag) => tag.startsWith("check:"))
            .map((tag) => tag.slice(6)),
          ...families
            .filter((row) => row.id === id)
            .flatMap((row) => row.tests ?? []),
        ]),
      ];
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
            component: part?.source ?? component,
            checks: checks.length ? checks : undefined,
            guidance: guidance(title),
          },
        },
      ];
    })
    .sort((a, b) => b.score - a.score || a.result.id.localeCompare(b.result.id))
    .map(({ result }) => result);
}
