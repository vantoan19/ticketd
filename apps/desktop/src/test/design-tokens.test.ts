import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { expect, it } from "vitest";

// Guards DESIGN.md section 11: stylesheets take colors and radii from the
// tokens in styles.css and never override with !important. Findings that
// predate this check are counted per file in KNOWN; a count may only fall.

const srcDir = join(__dirname, "..");

// Every remaining entry has its reason in the stylesheet. The !important ones
// beat the panel library's inline flex and display on the ticket workspace, or
// implement reduced motion. The #000 of a mask is alpha, not a color.
const KNOWN: Record<string, number> = {
  "features/tickets/ticket-board.css": 4,
  "styles.css": 11,
};

const catalogDir = join(srcDir, "../../design-system");
function filesUnder(dir: string, extension = ".css"): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) {
      if (
        dir.startsWith(catalogDir) &&
        [
          "node_modules",
          "coverage",
          "dist",
          "storybook-static",
          "target",
        ].includes(entry.name)
      )
        return [];
      return filesUnder(path, extension);
    }
    return path.endsWith(extension) &&
      (extension === ".css" || !path.includes(".test."))
      ? [path]
      : [];
  });
}

const stylesheets = [...filesUnder(srcDir), ...filesUnder(catalogDir)];

it("checks the Catalog preview and rejects literal styles", () => {
  expect(stylesheets).toContain(join(catalogDir, ".storybook", "preview.css"));
  expect(
    findings(
      ".preview { color: #fff; border-radius: 5px; background: var(--surface) !important; }",
    ),
  ).toHaveLength(3);
});

/** Raw colors, literal radii and !important, outside token definitions. */
function findings(css: string): string[] {
  const found: string[] = [];
  const body = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const rule of body.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    for (const declaration of (rule[2] ?? "").split(";")) {
      const [property = "", ...rest] = declaration.split(":");
      const name = property.trim();
      const value = rest.join(":").trim();
      if (!name || !value || name.startsWith("--")) continue;
      const rawColor = /#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?|oklch)\(/i;
      const literalRadius =
        /radius$/.test(name) &&
        /\d(?:px|rem)\b/.test(value) &&
        !value.includes("var(");
      // A literal fallback, var(--radius-md, 8px), hides a raw value inside a token.
      const literalFallback = /var[(][^)]*, *[^)]*(?:#[0-9a-f]{3,8}|[0-9]px)/i;
      if (rawColor.test(value) || literalRadius || literalFallback.test(value))
        found.push(`${name}: ${value}`);
      if (value.includes("!important")) found.push(`${name}: ${value}`);
    }
  }
  return found;
}

it("stylesheets take colors and radii from the design tokens", () => {
  const counts: Record<string, number> = {};
  const added: string[] = [];
  for (const file of stylesheets) {
    const key = relative(srcDir, file).replaceAll("\\", "/");
    const list = findings(readFileSync(file, "utf8"));
    if (list.length > 0) counts[key] = list.length;
    if (list.length > (KNOWN[key] ?? 0))
      added.push(`${key}:\n    ${list.join("\n    ")}`);
  }
  expect(
    counts,
    [
      "A count rose: replace the new value with a token from styles.css,",
      "such as var(--border), var(--radius), var(--radius-panel) or",
      "var(--radius-pill). A count fell: lower it in KNOWN to match.",
      ...added,
    ].join("\n"),
  ).toEqual(KNOWN);
});

it("no custom property is defined in terms of itself", () => {
  // A self-reference is invalid at computed-value time, so every use of the
  // token silently computes to its initial value (border-radius: 0).
  const cyclic: string[] = [];
  for (const file of stylesheets) {
    const css = readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    for (const m of css.matchAll(/(--[\w-]+)\s*:\s*([^;{}]*)/g)) {
      const [, name = "", value = ""] = m;
      if (new RegExp("var[(] *" + name + " *[,)]").test(value))
        cyclic.push(`${relative(srcDir, file)}: ${name}: ${value.trim()}`);
    }
  }
  expect(cyclic).toEqual([]);
});

it("the radius tokens match DESIGN.md section 4", () => {
  const css = readFileSync(join(srcDir, "styles.css"), "utf8");
  // The light token block: :root plus any data-theme-preview subtree.
  const root = css.slice(
    0,
    css.indexOf("}", css.indexOf("[data-theme-preview] {")),
  );
  const radius = (name: string) =>
    new RegExp(name + ": *([^;]+);").exec(root)?.[1]?.trim();
  expect(radius("--radius")).toBe("7px");
  expect(radius("--radius-card")).toBe("9px");
  expect(radius("--radius-segment")).toBe("5px");
  expect(radius("--radius-panel")).toBe("12px");
  expect(radius("--radius-tray")).toBe("14px");
  expect(radius("--radius-sheet")).toBe("var(--radius-panel)");
  expect(radius("--radius-pill")).toBe("9999px");
});

it("the desktop and scoped previews declare the Desktop 70 canvas and hierarchy", () => {
  const css = readFileSync(join(srcDir, "styles.css"), "utf8");
  const light = parseTokenBlock(css, "[data-theme-preview] {");
  const dark = parseTokenBlock(css, '[data-theme-preview="dark"] {');
  expect(resolveHex("--background", light)).toBe("#ffffff");
  expect(resolveHex("--background", dark, light)).toBe("#101010");
  expect(resolveHex("--surface", dark, light)).toBe("#101010");
  expect(light.get("--text-caption")).toBe("12px");
  expect(light.get("--text-ui")).toBe("13px");
  expect(light.get("--text-ui-line")).toBe("18px");
  expect(light.get("--text-title")).toBe("24px");
  expect(light.get("--text-title-line")).toBe("32px");
  expect(light.get("--pane-header-height")).toBe("48px");
  expect(light.get("--control-height")).toBe("28px");
  expect(light.get("--header-control-height")).toBe("var(--control-height)");
});

it("feature stylesheets do not restyle a shared part's colour, type or fill", () => {
  // docs/agents/ui.md step 1: a change to colour, type, size or shape of a
  // shared part is a variant on the part, not a selector in a feature file.
  const restyled: string[] = [];
  for (const file of stylesheets) {
    const key = relative(srcDir, file).replaceAll("\\", "/");
    if (key === "styles.css") continue;
    const css = readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    for (const rule of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      const selector = (rule[1] ?? "").trim();
      const last = selector.split(/[\s>+~,]+/).at(-1) ?? "";
      if (
        /\[data-(?:slot="(?:badge|section-header-actions|section-header-caption)"|variant="(?:source|tag|doc)")\]/.test(
          last,
        ) &&
        /(?:^|[;\s])(?:background|color|font-size|line-height)\s*:/.test(
          rule[2] ?? "",
        )
      )
        restyled.push(`${key}: ${selector}`);
    }
  }
  expect(restyled).toEqual([]);
});

it("the utility radii that shadcn parts use resolve to the one --radius", () => {
  // `rounded-md` and `rounded-lg` come from the Tailwind theme; a literal there
  // (Tailwind's own lg is 8px) puts an 8px corner beside the 6px of everything else.
  const css = readFileSync(join(srcDir, "styles.css"), "utf8");
  const theme = css.slice(css.indexOf("@theme inline"));
  for (const name of ["--radius-md", "--radius-lg"])
    expect(
      new RegExp(name + ": *([^;]+);").exec(theme)?.[1]?.trim(),
      name,
    ).toBe("var(--radius)");
});

function motionFindings(source: string): string[] {
  const offenders: string[] = [];
  const css = source.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const match of css.matchAll(
    /(?:^|[;{])\s*((?:animation|transition)(?:-[\w-]+)?)\s*:\s*([^;{}]+)/g,
  )) {
    const [, property = "", value = ""] = match;
    if (/\b[\d.]+m?s\b/.test(value)) offenders.push(match[0]);
    // Every time value must belong to the duration family. Shorthands also
    // take easing and the Tailwind animation default, which resolve via tokens.
    const names = [...value.matchAll(/var\((--[\w-]+)/g)].map(
      (m) => m[1] ?? "",
    );
    // A delay may also be whole cascade steps: --stagger times the step the
    // element holds (--enter-step, set by components/ui/enter.ts).
    const allowed = /-delay$/.test(property)
      ? /^--(?:dur-|stagger(?:-steps)?$|enter-step$)/
      : /-duration$/.test(property)
        ? /^--dur-/
        : /^--(?:dur-|ease-|spring-|animate-spin$|motion-swift$)/;
    if (names.some((name) => !allowed.test(name))) offenders.push(match[0]);
  }
  return offenders;
}

it("every stylesheet motion duration and delay comes from a motion token", () => {
  const offenders: string[] = [];
  for (const file of stylesheets)
    for (const finding of motionFindings(readFileSync(file, "utf8")))
      offenders.push(`${relative(srcDir, file)}: ${finding}`);
  expect(offenders).toEqual([]);
});

function endlessAnimationFindings(css: string): string[] {
  const clean = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const changes = new Map(
    [
      ...clean.matchAll(/@keyframes\s+([\w-]+)\s*\{((?:[^{}]*\{[^{}]*\})*)/g),
    ].map(([, name = "", steps = ""]) => [
      name,
      [...steps.matchAll(/([\w-]+)\s*:/g)].map((m) => m[1] ?? ""),
    ]),
  );
  const checkKeyframe = (name: string, findingsList: string[]) => {
    for (const property of changes.get(name) ?? []) {
      if (!/^(transform|translate|rotate|scale|opacity)$/.test(property)) {
        findingsList.push(`${name}: ${property}`);
      }
    }
  };
  const findingsList: string[] = [];
  for (const [, selector = "", body = ""] of clean.matchAll(
    /([^{}@]+)\{([^{}]*)\}/g,
  )) {
    const trimmedSelector = selector.trim();
    const isEndless =
      /animation(?:-iteration-count)?\s*:[^;{}]*\binfinite\b/.test(body) ||
      /animation\s*:[^;{}]*var\(--animate-spin\)/.test(body);
    if (!isEndless) continue;
    // An endless animation must never target an SVG element directly.
    for (const part of trimmedSelector.split(",")) {
      const leaf = part.trim();
      if (
        /(?:^|[\s>+~])svg(?![\w-])/.test(leaf) ||
        leaf === ".chat-spin" ||
        /\.pull-request-check-icon\b/.test(leaf)
      ) {
        findingsList.push(`svg-target: ${leaf}`);
      }
    }
    for (const [, value = ""] of body.matchAll(
      /animation\s*:\s*([^;{}]*(?:\binfinite\b|var\(--animate-spin\)))/g,
    )) {
      for (const part of value
        .split(/,(?![^(]*\))/)
        .filter(
          (item) =>
            item.includes("infinite") || item.includes("var(--animate-spin)"),
        )) {
        if (part.includes("var(--animate-spin)")) {
          checkKeyframe("spin", findingsList);
        }
        for (const token of part.trim().split(/\s+/)) {
          checkKeyframe(token, findingsList);
        }
      }
    }
    if (/animation-iteration-count\s*:[^;{}]*\binfinite\b/.test(body)) {
      for (const [, names = ""] of body.matchAll(
        /animation-name\s*:\s*([^;{}]+)/g,
      )) {
        for (const name of names.split(",").map((item) => item.trim())) {
          if (name) checkKeyframe(name, findingsList);
        }
      }
    }
  }
  return [...new Set(findingsList)];
}

it("an endless animation only moves, turns or fades a box, never an SVG or a background", () => {
  // Anything else repaints the window at the screen's full rate for as long as it runs.
  const css = stylesheets.map((file) => readFileSync(file, "utf8")).join("\n");
  expect(endlessAnimationFindings(css)).toEqual([]);
  expect(
    endlessAnimationFindings(
      "@keyframes glow { from { background-position: 0 0; } to { background-position: 100% 0; } } .box { animation: glow var(--dur-shimmer) linear infinite; }",
    ),
  ).toContain("glow: background-position");
  expect(
    endlessAnimationFindings(
      "@keyframes glow { from { background-position: 0 0; } to { background-position: 100% 0; } } .box { animation-name: glow; animation-iteration-count: infinite; }",
    ),
  ).toContain("glow: background-position");
  expect(
    endlessAnimationFindings(
      "@keyframes spin { to { transform: rotate(360deg); } } .icon > svg { animation: spin var(--dur-spin) steps(36) infinite; }",
    ),
  ).toContain("svg-target: .icon > svg");
});

it("every turning icon uses Spinner or a turning box, with no raw animate-spin or chat-spin", () => {
  const offenders: string[] = [];
  for (const file of [
    ...filesUnder(srcDir, ".tsx"),
    ...filesUnder(catalogDir, ".tsx"),
  ]) {
    const key = relative(srcDir, file).replaceAll("\\", "/");
    const source = readFileSync(file, "utf8");
    if (/\b(?:motion-safe:)?animate-spin\b/.test(source))
      offenders.push(`${key}: animate-spin`);
    if (/\bchat-spin\b/.test(source)) offenders.push(`${key}: chat-spin`);
    if (
      /<(?:LoaderCircle|RefreshCw|DesktopIcon)\b[^>]*\bdata-spinning\b/.test(
        source,
      )
    )
      offenders.push(`${key}: data-spinning on SVG`);
  }
  expect(offenders).toEqual([]);
});

it("rejects raw times and unrelated tokens in motion declarations", () => {
  expect(motionFindings("a { transition: color 120ms ease-out; }")).not.toEqual(
    [],
  );
  expect(
    motionFindings("a { animation-delay: var(--unrelated); }"),
  ).not.toEqual([]);
  expect(
    motionFindings("a { transition: color var(--dur-1) var(--ease-out); }"),
  ).toEqual([]);
});

it("allows whole stagger steps in a delay, and nowhere else", () => {
  expect(
    motionFindings(
      "a { animation-delay: calc(var(--stagger) * min(var(--enter-step, 0), var(--stagger-steps))); }",
    ),
  ).toEqual([]);
  expect(motionFindings("a { animation-delay: var(--stagger); }")).toEqual([]);
  expect(
    motionFindings("a { transition-duration: var(--stagger); }"),
  ).not.toEqual([]);
  expect(
    motionFindings("a { animation: fade var(--stagger) var(--ease-out); }"),
  ).not.toEqual([]);
});

function componentMotionFindings(source: string): string[] {
  const offenders: string[] = [];
  for (const match of source.matchAll(
    /(?<![\w-])(?:duration|delay)-(?:\d+|\[[^\]]+\]|\([^)]*\))/g,
  ))
    if (!/^(?:duration|delay)-\(--dur-[\w-]+\)$/.test(match[0]))
      offenders.push(match[0]);
  for (const match of source.matchAll(
    /(?:animation|transition)(?:Duration|Delay)\s*:\s*["'`]?[^,}\n]+/g,
  ))
    offenders.push(match[0]);
  // Arbitrary Tailwind values encode CSS whitespace as underscores.
  for (const match of source.matchAll(
    /(?:animate|transition)-\[([^\]]+)\]|\[(?:animation|transition):([^\]]+)\]/g,
  )) {
    const value = (match[1] ?? match[2] ?? "").replaceAll("_", " ");
    offenders.push(...motionFindings(`a { animation: ${value}; }`));
  }
  for (const match of source.matchAll(
    /\b(animation|transition)\s*:\s*(["'`])([^"'`]+)\2/g,
  )) {
    const declaration = `${match[1]}: ${match[3]};`;
    offenders.push(...motionFindings(`a { ${declaration} }`));
  }
  return offenders;
}

it("rejects raw times in arbitrary animation utilities and inline shorthands", () => {
  for (const source of [
    'className="animate-[spin_2s_linear_infinite]"',
    'className="[animation:spin_2s_linear_infinite]"',
    'style={{ animation: "spin 2s linear infinite" }}',
    'style={{ transition: "opacity 120ms ease-out" }}',
  ])
    expect(componentMotionFindings(source), source).not.toEqual([]);
  expect(
    componentMotionFindings('className="animate-spin duration-(--dur-2)"'),
  ).toEqual([]);
  expect(
    componentMotionFindings(
      'style={{ transition: "opacity var(--dur-2) var(--ease-out)" }}',
    ),
  ).toEqual([]);
});

it("component motion utilities use duration tokens", () => {
  const offenders: string[] = [];
  for (const file of [
    ...filesUnder(srcDir, ".tsx"),
    ...filesUnder(catalogDir, ".tsx"),
  ])
    for (const finding of componentMotionFindings(readFileSync(file, "utf8")))
      offenders.push(`${relative(srcDir, file)}: ${finding}`);
  expect(offenders).toEqual([]);
});

it("reduced motion zeroes every animation and transition duration token except loading delay, including previews", () => {
  const css = readFileSync(join(srcDir, "styles.css"), "utf8");
  const durations = [
    ...new Set(
      [...css.matchAll(/(--dur-[\w-]+):/g)].flatMap((m) =>
        m[1] ? [m[1]] : [],
      ),
    ),
  ];
  expect(durations).toContain("--dur-1");
  expect(durations).toContain("--dur-loading-delay");
  const reduced = css.slice(
    css.indexOf("@media (prefers-reduced-motion: reduce)"),
  );
  expect(reduced).toMatch(/:root,\s*\[data-theme-preview\]/);
  const keptInReducedMotion = new Set(["--dur-loading-delay"]);
  for (const token of durations) {
    if (keptInReducedMotion.has(token))
      expect(reduced).not.toContain(`${token}: 0ms;`);
    else expect(reduced).toContain(`${token}: 0ms;`);
  }
  expect(reduced).toContain("animation: none !important");
});

function parseTokenBlock(
  css: string,
  selectorMarker: string,
): Map<string, string> {
  const stripped = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const start = stripped.indexOf(selectorMarker);
  expect(start, `missing selector block ${selectorMarker}`).toBeGreaterThan(-1);
  const open = stripped.indexOf("{", start);
  const close = stripped.indexOf("}", open);
  const body = stripped.slice(open + 1, close);
  const tokens = new Map<string, string>();
  for (const match of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) {
    const [, name = "", value = ""] = match;
    tokens.set(name.trim(), value.trim());
  }
  return tokens;
}

function expectResolvedTokens(tokens: Map<string, string>) {
  const checked = new Set<string>();
  function visit(name: string, path: string[]) {
    if (checked.has(name)) return;
    expect(path, `circular token ${[...path, name].join(" → ")}`).not.toContain(
      name,
    );
    const value = tokens.get(name);
    expect(
      value,
      `missing token ${name} referenced by ${path.at(-1)}`,
    ).toBeDefined();
    for (const [, reference] of (value ?? "").matchAll(/var\(\s*(--[\w-]+)/g)) {
      if (reference) visit(reference, [...path, name]);
    }
    checked.add(name);
  }
  for (const name of tokens.keys()) visit(name, []);
}

it("every theme and Tailwind compatibility token resolves in both themes", () => {
  const css = readFileSync(join(srcDir, "styles.css"), "utf8");
  const light = parseTokenBlock(css, "[data-theme-preview] {");
  const dark = parseTokenBlock(css, '[data-theme-preview="dark"] {');
  const utilities = parseTokenBlock(css, "@theme inline");
  expectResolvedTokens(new Map([...light, ...utilities]));
  expectResolvedTokens(new Map([...light, ...dark, ...utilities]));
});

function resolveHex(
  tokenName: string,
  tokens: Map<string, string>,
  fallback?: Map<string, string>,
  seen = new Set<string>(),
): string {
  expect(seen.has(tokenName), `cycle resolving ${tokenName}`).toBe(false);
  seen.add(tokenName);
  const raw = tokens.get(tokenName) ?? fallback?.get(tokenName);
  expect(raw, `missing token ${tokenName}`).toBeDefined();
  const varMatch = /^var\(\s*(--[\w-]+)\s*\)$/.exec(raw ?? "");
  if (varMatch?.[1]) return resolveHex(varMatch[1], tokens, fallback, seen);
  const hex = (raw ?? "").trim().toLowerCase();
  expect(hex, `${tokenName} must resolve to a 3- or 6-digit hex`).toMatch(
    /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/,
  );
  if (hex.length === 4) {
    const r = hex[1] ?? "0";
    const g = hex[2] ?? "0";
    const b = hex[3] ?? "0";
    return `#${r}${r}${g}${g}${b}${b}`;
  }
  return hex;
}

function relativeLuminance(hex: string): number {
  const channels = [1, 3, 5].map((offset) => {
    const srgb = parseInt(hex.slice(offset, offset + 2), 16) / 255;
    return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
  });
  const [r = 0, g = 0, b = 0] = channels;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrastRatio(foregroundHex: string, backgroundHex: string): number {
  const l1 = relativeLuminance(foregroundHex);
  const l2 = relativeLuminance(backgroundHex);
  const [lighter, darker] = l1 >= l2 ? [l1, l2] : [l2, l1];
  return (lighter + 0.05) / (darker + 0.05);
}

it("semantic icon ink tokens meet WCAG contrast across card, surface, popover, and recessed in both themes", () => {
  const css = readFileSync(join(srcDir, "styles.css"), "utf8");
  const light = parseTokenBlock(css, "[data-theme-preview] {");
  const dark = parseTokenBlock(css, '[data-theme-preview="dark"] {');
  const themeInline = parseTokenBlock(css, "@theme inline");

  expect(themeInline.get("--color-icon-positive")).toBe("var(--icon-positive)");
  expect(themeInline.get("--color-icon-caution")).toBe("var(--icon-caution)");

  const surfaces = ["--card", "--surface", "--popover", "--recessed"] as const;
  const icons = [
    "--icon-positive",
    "--icon-caution",
    "--icon-progress",
    "--icon-review",
  ] as const;

  for (const icon of icons) {
    const lightInk = resolveHex(icon, light);
    const darkInk = resolveHex(icon, dark);
    for (const surface of surfaces) {
      const lightBg = resolveHex(surface, light);
      const darkBg = resolveHex(surface, dark, light);
      expect(
        contrastRatio(lightInk, lightBg),
        `light ${icon} (${lightInk}) on ${surface} (${lightBg})`,
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrastRatio(darkInk, darkBg),
        `dark ${icon} (${darkInk}) on ${surface} (${darkBg})`,
      ).toBeGreaterThanOrEqual(4.5);
    }
  }
});

it("dark ink tokens meet WCAG contrast on docked, raised and editable surfaces", () => {
  const css = readFileSync(join(srcDir, "styles.css"), "utf8");
  const light = parseTokenBlock(css, "[data-theme-preview] {");
  const dark = parseTokenBlock(css, '[data-theme-preview="dark"] {');

  const surfaces = [
    "--background",
    "--recessed",
    "--surface",
    "--card",
    "--popover",
  ] as const;
  const inks = [
    "--foreground",
    "--muted-foreground",
    "--disabled-foreground",
    "--link-foreground",
    "--destructive",
  ] as const;

  for (const ink of inks) {
    const darkInk = resolveHex(ink, dark);
    for (const surface of surfaces) {
      const darkBg = resolveHex(surface, dark, light);
      expect(
        contrastRatio(darkInk, darkBg),
        `dark ${ink} (${darkInk}) on ${surface} (${darkBg})`,
      ).toBeGreaterThanOrEqual(4.5);
    }
  }

  const lum = (token: string) =>
    relativeLuminance(resolveHex(token, dark, light));
  expect(lum("--background")).toBe(lum("--surface"));
  for (const raised of ["--popover", "--card", "--well", "--recessed"]) {
    expect(lum("--surface")).toBeLessThan(lum(raised));
  }

  for (const token of [
    "--stage-background",
    "--well-tray",
    "--well-ring",
    "--sheet",
    "--sheet-ring",
    "--shadow-tray",
    "--shadow-sheet",
    "--shadow-sheet-hover",
    "--shadow-paper-button",
    "--hairline",
    "--spine",
    "--chip-well",
  ]) {
    expect(light.get(token), `light ${token}`).toBeDefined();
    expect(dark.get(token), `dark ${token}`).toBeDefined();
  }
  for (const token of [
    "--scrollbar-thumb-idle",
    "--scrollbar-thumb-hover",
    "--scrollbar-thumb-active",
  ]) {
    expect(light.get(token), `light ${token}`).toBeDefined();
  }
});

it("Desktop 70 token reconciliation keeps destructive, error, chip-well, and sidebar-accent exact", () => {
  const css = readFileSync(join(srcDir, "styles.css"), "utf8");
  const light = parseTokenBlock(css, "[data-theme-preview] {");
  const dark = parseTokenBlock(css, '[data-theme-preview="dark"] {');

  expect(resolveHex("--chip-well", light)).toBe("#f5f5f5");
  expect(resolveHex("--chip-well", dark, light)).toBe("#232323");

  expect(resolveHex("--destructive", light)).toBe("#991b1b");
  expect(resolveHex("--destructive", dark, light)).toBe("#ff7a7f");
  expect(resolveHex("--error-foreground", light)).toBe("#b52729");
  expect(resolveHex("--error-foreground", dark, light)).toBe("#ff9087");

  // Active sidebar rows match Desktop 70 pixels (#ebebeb / #303030).
  expect(resolveHex("--sidebar-accent", light)).toBe("#ebebeb");
  expect(resolveHex("--sidebar-accent", dark, light)).toBe("#303030");

  // Light destructive and both error-foreground pairs meet WCAG 4.5:1.
  for (const surface of [
    "--background",
    "--recessed",
    "--surface",
    "--card",
    "--popover",
    "--error-surface",
  ] as const) {
    expect(
      contrastRatio(
        resolveHex("--destructive", light),
        resolveHex(surface, light),
      ),
      `light --destructive on ${surface}`,
    ).toBeGreaterThanOrEqual(4.5);
    expect(
      contrastRatio(
        resolveHex("--error-foreground", light),
        resolveHex(surface, light),
      ),
      `light --error-foreground on ${surface}`,
    ).toBeGreaterThanOrEqual(4.5);
    expect(
      contrastRatio(
        resolveHex("--error-foreground", dark, light),
        resolveHex(surface, dark, light),
      ),
      `dark --error-foreground on ${surface}`,
    ).toBeGreaterThanOrEqual(4.5);
  }
});
