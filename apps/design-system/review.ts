import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join, posix } from "node:path";
import ts from "typescript";

type Story = {
  id: string;
  title: string;
  name: string;
  story: string;
  status: string;
};

const catalog = "apps/design-system";
const desktop = "apps/desktop/src";
const isTest = (path: string) => /\.test\.tsx?$/.test(path);

function dependencies(root: string, file: string) {
  const text = readFileSync(join(root, file), "utf8");
  const specifiers = file.endsWith(".css")
    ? Array.from(
        text.matchAll(/@import\s+["']([^"']+)["']/g),
        (match) => match[1]!,
      )
    : ts
        .preProcessFile(text, true, true)
        .importedFiles.map((item) => item.fileName);
  const imports: string[] = [];
  for (const specifier of specifiers) {
    const path = specifier.split("?")[0]!;
    if (!path.startsWith(".") && !path.startsWith("@/")) continue;
    const base = path.startsWith("@/")
      ? posix.join(desktop, path.slice(2))
      : posix.join(posix.dirname(file), path);
    if (!base.startsWith("apps/")) continue;
    const candidates = /\.(?:tsx?|css|mdx)$/.test(base)
      ? [base]
      : [".ts", ".tsx", "/index.ts", "/index.tsx"].map((ext) => base + ext);
    const resolved = candidates.find((candidate) =>
      existsSync(join(root, candidate)),
    );
    if (resolved) imports.push(resolved);
  }
  return imports;
}

/** Walk local imports once, then follow their consumers back to stories and tests. */
export function affected(root: string, paths: string[], stories: Story[]) {
  const sources = paths.map((raw) => {
    const path = posix.normalize(raw.replaceAll("\\", "/"));
    if (!path.startsWith("apps/"))
      throw new Error("Use repository-relative paths under apps/");
    return path;
  });
  const files = new Set(stories.map((item) => item.story));
  const desktopSources = new Set<string>();
  for (const name of readdirSync(join(root, desktop), {
    encoding: "utf8",
    recursive: true,
  })) {
    const path = name.replaceAll("\\", "/");
    if (!/\.tsx?$/.test(path) || /\.(?:stories\.tsx|d\.ts)$/.test(path))
      continue;
    const file = desktop + "/" + path;
    files.add(file);
    if (!isTest(path) && !path.startsWith("test/")) desktopSources.add(file);
  }
  for (const test of readdirSync(join(root, catalog))) {
    if (isTest(test)) files.add(catalog + "/" + test);
  }
  const preview = catalog + "/.storybook/preview.tsx";
  if (existsSync(join(root, preview))) files.add(preview);
  const consumers = new Map<string, Set<string>>();
  for (const file of files) {
    for (const dependency of dependencies(root, file)) {
      files.add(dependency);
      const parents = consumers.get(dependency) ?? new Set<string>();
      parents.add(file);
      consumers.set(dependency, parents);
    }
  }
  return sources.map((source) => {
    const seen = new Set([source]);
    for (const changed of seen) {
      for (const parent of consumers.get(changed) ?? []) seen.add(parent);
    }
    const related = stories.filter(
      (item) => seen.has(item.story) || seen.has(preview),
    );
    const desktopConsumers = [...seen]
      .filter((path) => path !== source && desktopSources.has(path))
      .sort();
    const tests = new Set([...seen].filter(isTest));
    for (const suffix of [".test.ts", ".test.tsx"]) {
      const test = source.replace(/\.[^/.]+$/, suffix);
      if (test !== source && existsSync(join(root, test))) tests.add(test);
    }
    return {
      source,
      stories: related,
      consumers: desktopConsumers,
      tests: [...tests].sort(),
    };
  });
}
