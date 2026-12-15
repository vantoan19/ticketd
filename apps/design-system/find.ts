import { readFileSync } from "node:fs";
import { posix } from "node:path";

type Entry = {
  id: string;
  type: string;
  name: string;
  title: string;
  importPath: string;
  componentPath?: string;
  tags: string[];
};

const excluded = ["counterexample", "experimental", "deprecated"];

export function recommendations(entries: Entry[], query: string) {
  const search = query
    .toLowerCase()
    .replace(/[-"\s]+/g, " ")
    .trim();
  return entries.flatMap(
    ({ type, id, name, title, tags, importPath, componentPath }) => {
      if (
        type !== "story" ||
        !tags.includes("canonical") ||
        !tags.includes("manifest") ||
        excluded.some((tag) => tags.includes(tag))
      )
        return [];
      const intents = tags
        .filter((tag) => tag.startsWith("intent-"))
        .map((tag) => tag.slice("intent-".length).replaceAll("-", " "));
      if (
        ![title, name, ...intents].some((term) =>
          term.toLowerCase().includes(search),
        )
      )
        return [];
      return [
        {
          id,
          title,
          name,
          status: "canonical",
          intents,
          url: "http://127.0.0.1:6006/?path=/story/" + id,
          story: posix.join("apps/design-system", importPath),
          component:
            componentPath && posix.join("apps/design-system", componentPath),
          guidance: title.startsWith("Components/")
            ? "docs/design/components.md"
            : "DESIGN.md",
        },
      ];
    },
  );
}

if (import.meta.main) {
  const index = JSON.parse(
    readFileSync("../../target/catalog-index.json", "utf8"),
  );
  console.log(
    JSON.stringify(
      recommendations(
        Object.values(index.entries),
        process.argv.slice(2).join(" "),
      ),
      null,
      2,
    ),
  );
}
