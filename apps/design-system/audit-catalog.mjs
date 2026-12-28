import process from "node:process";
import { log } from "node:console";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { posix } from "node:path";
import { URL, fileURLToPath } from "node:url";
import ts from "typescript";
import { approved, sourcePath } from "./find.ts";
import { buildInventory } from "./inventory.mjs";
import { preferredExamples } from "./inventory-decisions.mjs";
import {
  catalog,
  desktop,
  isStory,
  isTest,
  scanModule,
  ui,
} from "./inventory-graph.mjs";

// These are tasks, not story IDs. Pages can move without changing their contract.
const required = {
  Foundations: "design-tokens",
  "Product Components":
    "record-link tag-picker plan-ring activity project-picker evidence record-picker reference-row status-icon ticket-row ticket-picker",
  "Layout Patterns":
    "application-shell list-and-detail reading-surface supporting-pane management-page settings-page conversation-layout board canvas",
  "Interaction Patterns":
    "back bulk-selection inline-editing save-conflict search background-refresh recover-failed-edit keyboard-focus dragging resizing motion-interruption",
  "Scenario Patterns":
    "create-record edit-record delete-record open-and-dismiss-overlays destructive-actions start-agent-work resume-work agent-progress human-input review-changes approval send-back tool-calls-and-results interrupted-work failed-work verification-results compare",
  "Product Examples":
    "tickets chats plans documents projects files inbox settings automations",
};

const shared = (path) =>
  path.startsWith(ui) &&
  !path.includes(".test.") &&
  !path.includes(".stories.") &&
  path.endsWith(".tsx");

// Track runtime exports. Types, hooks and utilities are not component families.
function parts(source, text) {
  const file = ts.createSourceFile(source, text, ts.ScriptTarget.Latest);
  const names = new Set();
  for (const node of file.statements) {
    if (
      ts.isExportDeclaration(node) &&
      !node.isTypeOnly &&
      node.exportClause &&
      ts.isNamedExports(node.exportClause)
    ) {
      for (const item of node.exportClause.elements)
        if (!item.isTypeOnly) names.add(item.name.text);
    }
    if (
      !node.modifiers?.some(
        (modifier) => modifier.kind === ts.SyntaxKind.ExportKeyword,
      )
    )
      continue;
    if (ts.isFunctionDeclaration(node) && node.name) names.add(node.name.text);
    if (ts.isVariableStatement(node))
      for (const item of node.declarationList.declarations)
        names.add(item.name.text);
  }
  return [...names].filter((name) => /^[A-Z][a-z]/.test(name)).sort();
}

function imports(source, text, named) {
  const paths = [];
  const file = ts.createSourceFile(source, text, ts.ScriptTarget.Latest);
  for (const node of file.statements) {
    if (!ts.isImportDeclaration(node)) continue;
    const clause = node.importClause;
    if (!clause || clause.isTypeOnly) continue;
    const bindings = clause.namedBindings;
    if (
      bindings &&
      ts.isNamedImports(bindings) &&
      bindings.elements.every((element) => element.isTypeOnly)
    )
      continue;
    const ref = node.moduleSpecifier.text;
    if (!ref.startsWith(".") && !ref.startsWith("@/")) continue;
    const path = ref.startsWith("@/")
      ? desktop + ref.slice(2)
      : posix.join(posix.dirname(source), ref);
    const resolved = path.endsWith(".tsx") ? path : path + ".tsx";
    paths.push(resolved);
    if (named && bindings && ts.isNamedImports(bindings)) {
      const names = named.get(resolved) ?? new Set();
      for (const item of bindings.elements)
        if (!item.isTypeOnly) names.add((item.propertyName ?? item.name).text);
      named.set(resolved, names);
    }
  }
  return paths;
}

function checkReferences(entries, files, exists, errors) {
  const ids = new Map(entries.map((entry) => [entry.id, entry.type]));
  const tokens = new Set();
  for (const [path, text] of files) {
    if (path.endsWith(".css"))
      for (const match of text.matchAll(/(--[\w-]+)\s*:/g))
        tokens.add(match[1]);
  }
  for (const [path, text] of files) {
    if (isTest(path) || (!path.startsWith(catalog) && !isStory(path))) continue;
    for (const [, kind, id] of text.matchAll(
      /(?:\?path=\/|\blink\(["'])(docs|story)\/([\w-]+)/g,
    )) {
      if (ids.get(id) !== kind) errors.push(path + ": broken story link " + id);
    }
    for (const [, target] of text.matchAll(
      /github\.com\/vantoan19\/ticketd\/(?:blob|tree)\/main\/([\w./-]+)/g,
    )) {
      if (!exists(target)) errors.push(path + ": missing source " + target);
    }
    for (const [, name] of text.matchAll(
      /(?:var\(\s*|[\w-]+-\()(--[\w-]+)(?=\s*[,)]|$)/g,
    )) {
      if (!tokens.has(name)) errors.push(path + ": unknown token " + name);
    }
  }
}

export function audit(
  entries,
  files,
  tasks = required,
  exists = (path) => files.has(path),
  checkout,
) {
  const errors = [];
  const rows = [];
  const stories = entries.filter((entry) => entry.type === "story");
  const canonical = entries.filter(approved);
  const other = stories.filter((entry) =>
    entry.tags.some((tag) =>
      [
        "counterexample",
        "deprecated",
        "experimental",
        "draft",
        "removed",
      ].includes(tag),
    ),
  );
  const docs = new Map(
    entries
      .filter((entry) => entry.type === "docs")
      .map((entry) => [entry.title, entry.id]),
  );
  if (docs.has("Foundations/Color and type"))
    docs.set(
      "Foundations/Token reference",
      docs.get("Foundations/Color and type"),
    );
  const dependencies = new Map();
  const tests = new Map();
  const named = new Map();
  const approvedSources = new Set(
    canonical.map((entry) => sourcePath(entry.importPath)),
  );
  for (const [path, text] of files) {
    if (
      !isStory(path) &&
      !isTest(path) &&
      !(path.startsWith(catalog) && path.endsWith(".tsx"))
    )
      continue;
    const direct = imports(
      path,
      text,
      approvedSources.has(path) ? named : null,
    );
    dependencies.set(path, direct);
    if (isTest(path))
      for (const dependency of direct) {
        const related = tests.get(dependency) ?? [];
        related.push(path);
        tests.set(dependency, related);
      }
  }
  checkReferences(entries, files, exists, errors);
  const claims = new Map();
  for (const entry of stories) {
    const source = sourcePath(entry.importPath);
    if (!files.has(source)) errors.push(entry.id + ": missing story " + source);
    if (entry.componentPath && !exists(sourcePath(entry.componentPath)))
      errors.push(entry.id + ": missing component " + entry.componentPath);
    if (entry.tags.includes("deprecated")) {
      const description = files.get(source) ?? "";
      if (!/replac/i.test(description) || !/migrat/i.test(description))
        errors.push(entry.id + ": missing replacement or migration guidance");
    }
    if (!approved(entry)) {
      if (entry.tags.includes("manifest") || entry.tags.includes("canonical"))
        errors.push(entry.id + ": inconsistent lifecycle tags");
      continue;
    }
    if (!entry.tags.some((tag) => /^intent-[a-z0-9]+(-[a-z0-9]+)*$/.test(tag)))
      errors.push(entry.id + ": missing intent");
    if (!docs.has(entry.title)) errors.push(entry.id + ": missing docs");
    if (
      !entry.title.startsWith("Foundations/") &&
      !/\bdescription\s*[:=]/.test(files.get(source) ?? "")
    )
      errors.push(entry.id + ": missing guidance");
    if (!entry.tags.includes("test"))
      errors.push(entry.id + ": missing Storybook test");
    const direct = new Set(dependencies.get(source));
    for (const path of direct) {
      if (path.startsWith(catalog))
        for (const child of dependencies.get(path) ?? []) direct.add(child);
      if (!shared(path)) continue;
      if (!files.has(path) && !exists(path.slice(0, -1)))
        errors.push(entry.id + ": removed component " + path);
      const uses = claims.get(path) ?? [];
      uses.push(entry);
      claims.set(path, uses);
    }
  }
  function add(section, label, entry, owner, duplicates = false) {
    if (!entry)
      errors.push(section + ": missing approved example for " + label);
    const source = entry ? sourcePath(entry.importPath) : null;
    const family = entry
      ? stories.filter(
          (item) => item.title === entry.title && !other.includes(item),
        )
      : [];
    const guidance = entry ? (docs.get(entry.title) ?? null) : null;
    const text = source ? (files.get(source) ?? "") : "";
    const checks = [
      ...new Set(
        [
          source,
          ...(dependencies.get(source) ?? []).filter((path) =>
            path.startsWith(catalog),
          ),
        ].flatMap((path) => tests.get(path) ?? []),
      ),
    ];
    const accessibility =
      /keyboard|focus|accessible|screen reader|aria-|\bTab\b/i.test(text);
    const names = owner ? exportsByModule.get(owner) : [];
    const indirect = names.filter((name) => !named.get(owner)?.has(name));
    const review = [];
    if (!guidance) review.push("Missing guidance");
    if (!checks.length) review.push("Confirm interaction checks");
    if (!accessibility) review.push("Review keyboard and naming guidance");
    if (family.length < 2) review.push("Check for missing states");
    if (indirect.length)
      review.push(
        "Check parts without direct story imports: " + indirect.join(", "),
      );
    if (duplicates) review.push("Review overlapping examples");

    rows.push({
      section,
      label,
      id: entry?.id ?? null,
      source: owner ?? source,
      docs: guidance,
      states: family.map((item) => ({ name: item.name, id: item.id })),
      tests: checks,
      accessibility,
      parts: names,
      review,
    });
  }
  const exportsByModule = new Map();
  for (const path of [...files.keys()].filter(shared).sort()) {
    const label = posix.basename(path, ".tsx");
    const names = parts(path, files.get(path));
    if (!names.length && !/\bexport\s+default\b/.test(files.get(path)))
      continue;
    const module = scanModule(path, files.get(path), files);
    if (module.reexports.length && !module.parts.length) continue;
    exportsByModule.set(path, names);
    const family = (claims.get(path) ?? []).filter((entry) =>
      /^(Components|Product Components)\//.test(entry.title),
    );
    const example =
      family.find((entry) => entry.id === preferredExamples[label]) ??
      family.find((entry) => entry.tags.includes("intent-" + label)) ??
      family.find(
        (entry) =>
          sourcePath(entry.importPath) === path.replace(".tsx", ".stories.tsx"),
      ) ??
      family[0];
    add("Shared UI", label, example, path);
  }
  for (const [section, list] of Object.entries(tasks))
    for (const intent of list.split(" ")) {
      const matches = canonical.filter(
        (entry) =>
          entry.title.startsWith(section + "/") &&
          entry.tags.includes("intent-" + intent),
      );
      add(
        section,
        intent,
        matches[0],
        null,
        new Set(matches.map((entry) => entry.title)).size > 1,
      );
    }
  const report = {
    rows,
    stories: stories.map((entry) => ({
      id: entry.id,
      title: entry.title,
      name: entry.name,
      source: sourcePath(entry.importPath),
      tags: entry.tags,
      approved: approved(entry),
    })),
    other,
    errors: [...new Set(errors)],
  };
  return checkout
    ? { ...report, inventory: buildInventory(entries, files, report, checkout) }
    : report;
}

const root = fileURLToPath(new URL("../../", import.meta.url));
export function catalogAudit(entries, checkout) {
  const read = (path) => readFileSync(root + path, "utf8");
  const files = new Map();
  for (const base of [desktop, catalog, catalog + ".storybook/"]) {
    for (const name of readdirSync(root + base, {
      recursive: base === desktop,
    }).sort()) {
      const path = base + name.replaceAll("\\", "/");
      if (
        shared(path) ||
        isStory(path) ||
        isTest(path) ||
        (checkout && base === desktop && /\.(tsx?|json)$/.test(path)) ||
        path.endsWith(".css") ||
        (base === catalog && /\.(mdx|tsx)$/.test(path))
      )
        files.set(path, read(path));
    }
  }
  return audit(
    entries,
    files,
    required,
    (path) => existsSync(root + path),
    checkout,
  );
}
if (import.meta.main) {
  const entries = Object.values(
    JSON.parse(readFileSync(root + "target/catalog-index.json", "utf8"))
      .entries,
  );
  const git = (...args) =>
    execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
  const { inventory, ...report } = catalogAudit(entries, {
    revision: git("rev-parse", "HEAD"),
    dirty: Boolean(git("status", "--porcelain")),
  });
  writeFileSync(root + "target/catalog-coverage.json", JSON.stringify(report));
  writeFileSync(
    root + "target/component-inventory.json",
    JSON.stringify(inventory, null, 2) + "\n",
  );
  log(
    report.rows.length +
      " coverage entries, " +
      report.stories.filter((story) => story.approved).length +
      " approved references, " +
      report.stories.length +
      " stories, " +
      report.errors.length +
      " defects",
  );
  log(
    "Component inventory: target/component-inventory.json (" +
      inventory.revision +
      ")",
  );
  if (report.errors.length) {
    log(report.errors.join("\n"));
    if (!process.argv.includes("--report-only")) process.exitCode = 1;
  }
}
