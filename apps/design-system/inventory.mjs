import { posix } from "node:path";
import { approved, sourcePath } from "./find.ts";
import {
  handoff,
  layoutModules,
  preferredExamples,
  runtimeEvidence,
  screenModules,
  sharedDecisions,
  supportModules,
} from "./inventory-decisions.mjs";
import {
  buildGraph,
  desktop,
  isStory,
  isTest,
  trace,
  ui,
} from "./inventory-graph.mjs";

const levels = [
  "Tokens",
  "Base components",
  "Composites",
  "Product components",
  "Layouts",
  "Screens",
];
const development = new Set([
  "features/markdown/PlatePrototype.tsx",
  "features/chats/fixtures.ts",
]);
const cleanupOwner = "T-UB916";

function foundations(files, report) {
  const source = desktop + "styles.css";
  const text = (files.get(source) ?? "").replace(/\/\*[\s\S]*?\*\//g, "");
  const values = new Map();
  const aliases = [];
  // The theme header ends at the utility aliases. Later rules own local layout values.
  const themeEnd = /@theme\s+inline\s*\{[^{}]*\}/.exec(text);
  const header = themeEnd
    ? text.slice(0, themeEnd.index + themeEnd[0].length)
    : text;
  for (const [, selector, block] of header.matchAll(/([^{}]+)\{([^{}]+)\}/g)) {
    const dark = /data-theme(?:-preview)?=["']dark["']/.test(selector);
    const theme = selector.includes("@theme");
    if (!dark && !theme && !selector.includes(":root")) continue;
    for (const [, name, value] of block.matchAll(
      /(--[\w-]+)\s*:\s*([^;]+);/g,
    )) {
      if (theme) {
        aliases.push({ name, value: value.trim() });
      } else {
        const token = values.get(name) ?? { name };
        token[dark ? "dark" : "light"] = value.trim();
        values.set(name, token);
      }
    }
  }
  const iconRegistry = desktop + "assets/icons/icons.json";
  const drawings = new Map();
  for (const [name, drawing] of Object.entries(
    JSON.parse(files.get(iconRegistry) ?? "{}"),
  )) {
    const names = drawings.get(drawing) ?? [];
    names.push(name);
    drawings.set(drawing, names);
  }
  return {
    level: 0,
    name: levels[0],
    owner: "T-UB870",
    source,
    example:
      report.rows.find((row) => row.section === "Foundations")?.id ?? null,
    checks: ["apps/desktop/src/test/design-tokens.test.ts"],
    tokens: [...values.values()],
    utilityAliases: aliases,
    iconRegistry,
    icons: [...drawings].map(([drawing, names]) => {
      const name =
        names.find(
          (candidate) => candidate === posix.basename(drawing, ".svg"),
        ) ?? names[0];
      return {
        source: desktop + "assets/icons/" + drawing,
        name,
        aliases: names.filter((candidate) => candidate !== name),
      };
    }),
  };
}

function productionSource(path) {
  if (
    !path.startsWith(desktop) ||
    isTest(path) ||
    isStory(path) ||
    path.endsWith(".d.ts")
  )
    return false;
  const local = path.slice(desktop.length);
  return (
    !development.has(local) &&
    !local.startsWith("test/") &&
    !/(?:test-harness|test-utils|test-support|\/testing|activity-testing|fixtures)\.[jt]sx?$/.test(
      local,
    )
  );
}

function destinations(files) {
  const path = desktop + "components/layout/WorkspaceSidebar.tsx";
  const view =
    (files.get(path) ?? "").match(/export type View\s*=([^;]+);/)?.[1] ?? "";
  const scopes = [...view.matchAll(/"([^"]+)"/g)].map((match) => match[1]);
  return {
    source: path,
    families: scopes.filter((scope) => !scope.startsWith("archived-")),
    archiveScopes: scopes.filter((scope) => scope.startsWith("archived-")),
  };
}

export function buildInventory(entries, files, report, checkout) {
  const { modules, consumers } = buildGraph(files);
  const reachable = trace([desktop + "main.tsx"], (source) =>
    (modules.get(source)?.edges ?? [])
      .map((edge) => edge.from)
      .filter(productionSource),
  );
  const examples = new Map(
    entries.filter(approved).map((entry) => [entry.id, entry]),
  );
  const reference = (id) => {
    const entry = examples.get(id);
    return (
      entry && { id, source: sourcePath(entry.importPath), title: entry.title }
    );
  };
  const sharedFamilies = [];
  const components = [];
  const support = [];
  const uncertain = [];
  const reexports = [];
  const apparentlyUnusedExports = [];
  const coverage = new Map(
    report.rows
      .filter((row) => row.section === "Shared UI")
      .map((row) => [row.source, row]),
  );
  const storiesBySource = new Map();
  for (const entry of examples.values()) {
    const source = sourcePath(entry.importPath);
    const ids = storiesBySource.get(source) ?? [];
    ids.push(entry.id);
    storiesBySource.set(source, ids);
  }
  for (const [source, module] of modules) {
    if (!productionSource(source)) continue;
    const local = source.slice(desktop.length);
    const catalogRow = coverage.get(source);
    const decision = catalogRow && sharedDecisions.get(catalogRow.label);
    const key = catalogRow?.label ?? local;
    const evidence = runtimeEvidence[key];
    const isTsx = source.endsWith(".tsx");
    const uses = consumers.get(source) ?? [];
    const directImporters = uses.filter(({ source }) =>
      productionSource(source),
    );
    if (module.reexports?.length)
      reexports.push({ source, exports: module.reexports });

    if (
      !reachable.has(source) &&
      (isTsx || (source.startsWith(ui) && module.parts?.length))
    ) {
      uncertain.push({
        source,
        owner: decision?.owner ?? cleanupOwner,
        reason: "No detected production path from the desktop entry.",
        parts: module.parts,
        directImporters,
      });
    }
    if (
      !isTsx ||
      supportModules.has(local) ||
      (!catalogRow && !module.parts.length) ||
      (!catalogRow &&
        !module.rendersJsx &&
        !layoutModules.has(local) &&
        !screenModules.has(local))
    ) {
      if (
        (isTsx && reachable.has(source)) ||
        (source.startsWith(ui) && source.endsWith(".ts"))
      )
        support.push({
          source,
          directImporters,
          reachedFromAppEntry: reachable.has(source),
        });
      continue;
    }
    let level = decision?.level ?? null;
    if (!catalogRow) {
      if (
        /^features\/settings\/pages\/[^/]+Page\.tsx$/.test(local) ||
        screenModules.has(local)
      )
        level = 5;
      else if (
        local.startsWith("components/layout/") ||
        layoutModules.has(local)
      )
        level = 4;
      else level = 3;
    }
    if (catalogRow && level === null)
      uncertain.push({
        source,
        owner: "T-UB872",
        reason: "Shared family needs a reviewed owner and level.",
      });

    const impact = trace([source], (path) =>
      (consumers.get(path) ?? []).map((edge) => edge.source),
    );
    const direct = new Set(directImporters.map((entry) => entry.source));
    const indirectConsumers = [...impact]
      .filter(
        (path) => path !== source && !direct.has(path) && reachable.has(path),
      )
      .sort();
    const checks = {
      directTests: [
        ...new Set(uses.map((entry) => entry.source).filter(isTest)),
      ].sort(),
      affectedTests: [...impact].filter(isTest).sort(),
      storyChecks: [...impact]
        .flatMap((path) => storiesBySource.get(path) ?? [])
        .filter((id) => examples.get(id).tags.includes("test"))
        .sort(),
    };
    const candidate = uses.flatMap(
      ({ source }) => storiesBySource.get(source) ?? [],
    )[0];
    const owner =
      decision?.owner ??
      (catalogRow ? "T-UB872" : local.split("/").slice(0, 2).join("/"));
    const preferred = preferredExamples[key];
    const recommendation = evidence?.exampleGap
      ? null
      : reference(preferred ?? catalogRow?.id ?? candidate);
    const example =
      recommendation && (!preferred || impact.has(recommendation.source))
        ? recommendation
        : null;
    const experienceChecks =
      evidence?.checks.filter((path) => files.has(path)) ?? [];
    const gaps = [];
    if (!example && (catalogRow || preferred || evidence?.exampleGap))
      gaps.push({
        owner,
        reason:
          evidence?.exampleGap ?? "Restore the preferred approved example.",
      });
    const row = {
      source,
      level,
      owner,
      parts: module.parts,
      directImporters,
      indirectConsumers,
      reachedFromAppEntry: reachable.has(source),
      example,
      checks,
      ...(evidence && {
        runtimeEvidence: { usage: evidence.usage, checks: experienceChecks },
      }),
      ...(evidence?.states && {
        responsibility: decision?.responsibility ?? evidence.responsibility,
        states: evidence.states,
        selectionGuidance: evidence.guidance,
        publicEntry: "@/" + local.replace(/\.tsx$/, ""),
        dependencies: [...new Set(module.edges.map(({ from }) => from))].sort(),
        gaps,
      }),
    };
    if (catalogRow) {
      if (!decision)
        gaps.push({
          owner,
          reason: "Confirm the family responsibility and change owner.",
        });
      if (!catalogRow.states.length)
        gaps.push({ owner, reason: "Record demonstrated states." });
      if (!module.variants.length && !evidence?.variants)
        gaps.push({
          owner,
          reason:
            "Confirm supported variants and document state combinations in the public source or example.",
        });
      if (!checks.directTests.length && !experienceChecks.length)
        gaps.push({
          owner,
          reason:
            "Confirm a focused check for this family in the listed affected checks.",
        });
      sharedFamilies.push({
        ...row,
        family: catalogRow.label,
        responsibility: decision?.responsibility ?? null,
        publicEntry: "@/" + local.replace(/\.tsx$/, ""),
        variants: module.variants,
        variantsInGuidance: evidence?.variants ?? [],
        demonstratedStates: catalogRow.states,
        guidance: catalogRow.docs,
        relatedUsageExamples: [
          ...new Set(
            uses.flatMap(({ source }) => storiesBySource.get(source) ?? []),
          ),
        ]
          .filter((id) => id !== example?.id)
          .sort(),
        runtimeEvidence: row.runtimeEvidence ?? null,
        gaps,
      });
      const reached = directImporters.filter(({ source }) =>
        reachable.has(source),
      );
      for (const name of module.parts) {
        if (
          reached.some(
            (edge) => edge.kind === "import" && edge.names.includes(name),
          )
        )
          continue;
        apparentlyUnusedExports.push({
          source,
          name,
          internalReferenceDetected: module.internal.includes(name),
          wildcardConsumerDetected: reached.some((edge) =>
            edge.names.includes("*"),
          ),
          reexportRoutes: uses
            .filter((edge) => edge.kind === "re-export")
            .filter(
              (edge) => edge.names.includes(name) || edge.names.includes("*"),
            )
            .map((edge) => edge.source),
        });
      }
    }
    if (level !== null && (reachable.has(source) || catalogRow))
      components.push(row);
  }
  for (const local of development)
    if (files.has(desktop + local))
      support.push({ source: desktop + local, reason: "Development fixture." });

  const foundation = foundations(files, report);
  const handoffSources = new Map([
    ...components.map((row) => [row.source.slice(desktop.length), row]),
    ...sharedFamilies.map((row) => [row.family, row]),
  ]);
  const handoffGroups = handoff.map(([id, name, sources, story]) => {
    const counterparts = sources.split(" ").map((name) => ({
      name,
      source: handoffSources.get(name)?.source ?? null,
      owner: handoffSources.get(name)?.owner ?? "T-UB872",
    }));
    const example = reference(story) ?? null;
    return {
      id,
      name,
      counterparts,
      example,
      ...(!example && { missingExample: story, owner: "T-UB872" }),
    };
  });
  const observed = {
    revision: "1d967c5c1",
    shared: 67,
    catalogEntries: 124,
    approvedReferences: 82,
    stories: 136,
  };
  const current = {
    shared: sharedFamilies.length,
    catalogEntries: report.rows.length,
    approvedReferences: examples.size,
    stories: report.stories.length,
    handoffGroups: handoffGroups.length,
  };
  return {
    ...checkout,
    levels: [
      foundation,
      ...levels.slice(1).map((name, index) => ({
        level: index + 1,
        name,
        sources: components
          .filter((row) => row.level === index + 1)
          .map((row) => row.source),
      })),
    ],
    sharedFamilies,
    components: components.filter((row) => !coverage.has(row.source)),
    destinations: destinations(files),
    support,
    uncertain,
    reexports,
    handoffGroups,
    comparison: {
      approvedBaseline: {
        shared: 65,
        catalogEntries: 122,
        approvedReferences: 81,
        stories: 134,
        handoffGroups: 33,
      },
      observed,
      current,
      sinceObserved: Object.fromEntries(
        ["shared", "catalogEntries", "approvedReferences", "stories"].map(
          (key) => [key, current[key] - observed[key]],
        ),
      ),
      observedAdditions: [
        "S02 added DesktopIcon and a canonical Icons story. The Icons example demonstrates named actions and works alongside Choice List as usage coverage.",
        "S09 added PaperWait as the sustained first-read illustration under the Waiting example. It shares the existing waiting policy and example family.",
        "Popover added its pane-edge state without claiming a second approved reference.",
      ],
      equivalentCoverage:
        "Handoff groups map to current production counterparts and an approved representative example. Automations shows production run inspection with synthetic history. Files, Canvas, and comparison examples cover parts of Artifact review, and supporting pane examples cover tool layout. Full feature journeys remain with their adoption owners.",
      catalogDefects: report.errors,
    },
    cleanup: {
      owner: cleanupOwner,
      apparentlyUnusedExports,
      review:
        "Review source-local uses, re-exports, namespace or dynamic imports, alternate entry points, and persisted scopes before retiring anything.",
    },
    interpretation: {
      directImporters:
        "Local file dependencies in desktop source, including re-exports and literal dynamic imports. A listed importer can be outside the traced App path.",
      indirectConsumers:
        "Production modules reached from the desktop entry that depend on this module through other files.",
      runtimeEvidence:
        "Maintained usage references. A static path, a Storybook example, and a test reference are separate evidence. The generator does not execute them.",
      uncertain:
        "Investigate missing owners and paths with their listed owner. Static analysis cannot prove absence of runtime use.",
    },
  };
}
