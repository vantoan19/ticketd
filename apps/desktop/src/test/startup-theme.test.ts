// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { runInNewContext } from "node:vm";
import { expect, it } from "vitest";

// The blocking script must work before React and its dependencies load, under
// the desktop's script-src 'self' policy (no inline script allowance).
const desktop = join(__dirname, "..", "..");
const bootstrap = readFileSync(join(desktop, "public", "theme.js"), "utf8");

it("starts the webview in the stored theme before loading application modules", () => {
  for (const [stored, systemDark, expected] of [
    ['{"theme":"dark"}', false, "dark"],
    ['{"theme":"light"}', true, "light"],
    ['{"theme":"system"}', true, "dark"],
    ["corrupt", true, "dark"],
    [null, false, "light"],
  ] as const) {
    const root = {
      dataset: { theme: "" } as Record<string, string | undefined>,
      classList: { toggle() {} },
      style: { colorScheme: "" },
    };
    runInNewContext(bootstrap, {
      localStorage: { getItem: () => stored },
      matchMedia: () => ({ matches: systemDark }),
      document: { documentElement: root },
    });
    expect(root.dataset.theme).toBe(expected);
    expect(root.style.colorScheme).toBe(expected);
  }
  const html = readFileSync(join(desktop, "index.html"), "utf8");
  expect(html.indexOf('href="/startup.css"')).toBeLessThan(
    html.indexOf('src="/theme.js"'),
  );
  expect(html.indexOf('src="/theme.js"')).toBeLessThan(
    html.indexOf('type="module"'),
  );
  expect(html).not.toMatch(/<script(?![^>]*\bsrc=)[^>]*>/i);
  expect(html).not.toMatch(/<style[\s>]/i);
  expect(html).not.toMatch(/\sstyle=/i);
  const config = JSON.parse(
    readFileSync(join(desktop, "src-tauri", "tauri.conf.json"), "utf8"),
  );
  expect(config.app.windows[0].visible).toBe(false);
});

it("a module-load failure has a visible restart step when the native watchdog reveals it", () => {
  const html = readFileSync(join(desktop, "index.html"), "utf8");
  const page = new DOMParser().parseFromString(html, "text/html");
  const frame = page.getElementById("startup-frame");
  expect(frame).not.toBeNull();
  expect(page.querySelector(".startup-loading-label")?.textContent).toBe(
    "Loading…",
  );
  expect(page.querySelectorAll(".startup-row-item")).toHaveLength(7);
  expect(page.querySelector(".startup-upgrade-title")?.textContent).toBe(
    "Upgrading your workspace",
  );
  expect(page.querySelector(".startup-step-preparing")?.textContent).toBe(
    "Preparing backup…",
  );
  const failure = page.getElementById("startup-failure");
  expect(failure).not.toBeNull();
  expect(failure?.hidden).toBe(true);
  const fallback = readFileSync(
    join(desktop, "public", "startup-fallback.js"),
    "utf8",
  );
  page.documentElement.dataset.theme = "dark";
  runInNewContext(fallback, { document: page });
  expect(frame?.hidden).toBe(true);
  expect(failure?.hidden).toBe(false);
  expect(failure?.style.backgroundColor).toBe("rgb(16, 16, 16)");
  expect(failure?.style.color).toBe("rgb(244, 244, 244)");
  expect(failure?.style.position).toBe("fixed");
  expect(failure?.style.inset).toBe("0px");
  expect(failure?.textContent).toContain("Quit and reopen ticketd");
  page.documentElement.dataset.theme = "light";
  runInNewContext(fallback, { document: page });
  expect(failure?.style.backgroundColor).toBe("rgb(255, 255, 255)");
  expect(failure?.style.color).toBe("rgb(19, 19, 19)");

  // React replaces the initial content. A stalled native paint must reveal the
  // usable application without replacing it with a spurious startup error.
  const root = page.getElementById("root");
  if (root) root.innerHTML = "<main><h1>All tickets</h1></main>";
  runInNewContext(fallback, { document: page });
  expect(root?.textContent).toBe("All tickets");
});

it("prepares the native frame even if application modules never load", async () => {
  const calls: [string, unknown][] = [];
  const root = {
    dataset: {} as Record<string, string | undefined>,
    classList: { toggle() {} },
    style: {},
  };
  const context: {
    ticketdThemePainted?: Promise<unknown>;
    ticketdStartupMode?: string;
  } = {};
  runInNewContext(
    bootstrap,
    Object.assign(context, {
      localStorage: {
        getItem: () => '{"theme":"dark","sidebarCollapsed":true}',
      },
      matchMedia: () => ({ matches: false }),
      document: { documentElement: root },
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: "main" } },
        invoke: async (command: string, args: unknown) => {
          calls.push([command, args]);
          if (command === "plugin:window|is_decorated") return false;
          if (command === "workspace_needs_upgrade") return "none";
          return null;
        },
      },
    }),
  );
  expect(root.dataset.sidebarCollapsed).toBe("true");
  expect(root.dataset.startupFrame).toBe("launch");
  expect(context.ticketdStartupMode).toBe("launch");
  // main.tsx reveals the window once the paint settles.
  expect(context.ticketdThemePainted).toBeDefined();
  await context.ticketdThemePainted;
  expect(root.dataset.windowBar).toBe("");
  expect(calls).toContainEqual([
    "plugin:window|set_theme",
    { label: "main", value: "dark" },
  ]);
  expect(calls).toContainEqual([
    "plugin:window|set_background_color",
    { label: "main", value: "#101010" },
  ]);
  expect(calls).toContainEqual([
    "plugin:webview|set_webview_background_color",
    { label: "main", value: "#101010" },
  ]);
  expect(calls).toContainEqual([
    "plugin:window|is_decorated",
    { label: "main" },
  ]);
  expect(calls).toContainEqual(["workspace_needs_upgrade", undefined]);
});

it("switches the first frame to upgrade or waiting before reveal and suppresses quick-capture", async () => {
  for (const mode of ["upgrade", "waiting"] as const) {
    const root = {
      dataset: {} as Record<string, string | undefined>,
      classList: { toggle() {} },
      style: {},
    };
    const context: {
      ticketdThemePainted?: Promise<unknown>;
      ticketdStartupMode?: string;
    } = {};
    runInNewContext(
      bootstrap,
      Object.assign(context, {
        localStorage: { getItem: () => null },
        matchMedia: () => ({ matches: false }),
        document: { documentElement: root },
        requestAnimationFrame: (cb: () => void) => cb(),
        __TAURI_INTERNALS__: {
          metadata: { currentWindow: { label: "main" } },
          invoke: async (command: string) => {
            if (command === "workspace_needs_upgrade") return mode;
            if (command === "plugin:window|is_decorated") return true;
            return null;
          },
        },
      }),
    );
    await context.ticketdThemePainted;
    expect(root.dataset.startupFrame).toBe(mode);
    expect(context.ticketdStartupMode).toBe(mode);
    expect("windowBar" in root.dataset).toBe(false);
  }

  // Quick Capture sets window theme, skips background/upgrade IPC, and suppresses #startup-frame.
  const qcCalls: [string, unknown][] = [];
  const qcRoot = {
    dataset: {} as Record<string, string | undefined>,
    classList: { toggle() {} },
    style: {},
  };
  const qcCtx: {
    ticketdThemePainted?: Promise<unknown>;
    ticketdStartupMode?: string;
  } = {};
  runInNewContext(
    bootstrap,
    Object.assign(qcCtx, {
      localStorage: { getItem: () => null },
      matchMedia: () => ({ matches: false }),
      document: { documentElement: qcRoot },
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: "quick-capture" } },
        invoke: async (command: string, args: unknown) => {
          qcCalls.push([command, args]);
        },
      },
    }),
  );
  await qcCtx.ticketdThemePainted;
  expect(qcRoot.dataset.startupFrame).toBe("none");
  expect(qcCtx.ticketdStartupMode).toBe("none");
  expect(qcCalls).toEqual([
    ["plugin:window|set_theme", { label: "quick-capture", value: null }],
  ]);
});

it("keeps public/startup.css color tokens identical to styles.css", () => {
  const startupCss = readFileSync(
    join(desktop, "public", "startup.css"),
    "utf8",
  );
  const stylesCss = readFileSync(join(desktop, "src", "styles.css"), "utf8");

  const normalizeValue = (raw: string) => {
    const clean = raw.trim().toLowerCase().replace(/\s+/g, " ");
    if (/^#[0-9a-f]{3}$/.test(clean)) {
      return `#${clean[1]}${clean[1]}${clean[2]}${clean[2]}${clean[3]}${clean[3]}`;
    }
    return clean;
  };
  const extractBlock = (css: string, selector: string) => {
    const index = css.indexOf(selector);
    expect(index, selector).toBeGreaterThan(-1);
    const open = css.indexOf("{", index);
    const close = css.indexOf("}", open);
    return css.slice(open + 1, close);
  };
  const extractProp = (block: string, name: string) => {
    const match = new RegExp(`(?:^|[;\\s])${name}:\\s*([^;]+);`).exec(block);
    expect(match?.[1], `${name} in block`).toBeTruthy();
    return normalizeValue(match![1]!);
  };

  const sfLight = extractBlock(startupCss, "#startup-frame {");
  const sfDark = extractBlock(
    startupCss,
    'html[data-theme="dark"] #startup-frame {',
  );
  const appLight = extractBlock(stylesCss, ":root,\n[data-theme-preview] {");
  const appDark = extractBlock(stylesCss, ':root[data-theme="dark"],');
  const appValue = (block: string, name: string): string => {
    const value = block.includes(`${name}:`)
      ? extractProp(block, name)
      : extractProp(appLight, name);
    return value.replace(/var\((--[\w-]+)\)/g, (_, reference: string) =>
      appValue(block, reference),
    );
  };

  for (const [sfVar, appVar] of [
    ["--sf-background", "--background"],
    ["--sf-surface", "--surface"],
    ["--sf-recessed", "--recessed"],
    ["--sf-foreground", "--foreground"],
    ["--sf-muted-fg", "--muted-foreground"],
    ["--sf-accent", "--accent"],
    ["--sf-hover", "--hover"],
    ["--sf-primary", "--primary"],
    ["--sf-primary-fg", "--primary-foreground"],
    ["--sf-border", "--border"],
    ["--sf-group-hairline", "--group-hairline"],
    ["--sf-header-boundary", "--header-boundary"],
    ["--sf-shadow-border-base", "--shadow-border-base"],
  ] as const) {
    expect(extractProp(sfLight, sfVar), `light ${sfVar}`).toBe(
      appValue(appLight, appVar),
    );
    expect(extractProp(sfDark, sfVar), `dark ${sfVar}`).toBe(
      appValue(appDark, appVar),
    );
  }

  // Pre-frame :where(...) html/body rules must also match --background and --foreground.
  const preframeLight = extractBlock(
    startupCss,
    ':where(\n  html:not([data-startup-frame="none"]):not(.qc-window),',
  );
  const preframeDark = extractBlock(
    startupCss,
    ':where(\n  html[data-theme="dark"]:not([data-startup-frame="none"]):not(.qc-window)',
  );
  expect(extractProp(preframeLight, "background")).toBe(
    extractProp(appLight, "--background"),
  );
  expect(extractProp(preframeLight, "color")).toBe(
    extractProp(appLight, "--foreground"),
  );
  expect(extractProp(preframeDark, "background")).toBe(
    extractProp(appDark, "--background"),
  );
  expect(extractProp(preframeDark, "color")).toBe(
    extractProp(appDark, "--foreground"),
  );
  // Keep font-family scoped to #startup-frame so body still inherits Geist from :root.
  expect(preframeLight).not.toContain("font-family");
  expect(sfLight).toContain("font-family");
});

it("awaits ticketdThemePainted before mounting React in main.tsx", () => {
  const mainTsx = readFileSync(join(desktop, "src", "main.tsx"), "utf8");
  const bootMountTsx = readFileSync(
    join(desktop, "src", "app", "boot-mount.tsx"),
    "utf8",
  );
  const awaitIdx = mainTsx.indexOf(
    "Promise.resolve(window.ticketdThemePainted)",
  );
  const mountIdx = mainTsx.indexOf("mountMainShell(root");
  expect(awaitIdx).toBeGreaterThan(-1);
  expect(mountIdx).toBeGreaterThan(awaitIdx);
  expect(bootMountTsx).toContain("createRoot(root");
});

it("opens an unchosen sidebar folded only between 768px and 1179px", () => {
  const folded = (stored: string | null, narrow: boolean) => {
    const root = {
      dataset: {} as Record<string, string | undefined>,
      classList: { toggle() {} },
      style: {},
    };
    runInNewContext(bootstrap, {
      localStorage: { getItem: () => stored },
      matchMedia: (query: string) => ({
        matches: query.includes("1179px") && narrow,
      }),
      document: { documentElement: root },
    });
    return root.dataset.sidebarCollapsed === "true";
  };
  expect(folded(null, true)).toBe(true);
  expect(folded(null, false)).toBe(false);
  expect(folded('{"sidebarCollapsed":false}', true)).toBe(true);
  expect(folded('{"sidebar":"open"}', true)).toBe(false);
  expect(folded('{"sidebar":"folded"}', false)).toBe(true);
});

it("draws the startup skeleton at the app's sidebar sizes", () => {
  const read = (...path: string[]) =>
    readFileSync(join(desktop, ...path), "utf8");
  const startupCss = read("public", "startup.css");
  const stylesCss = read("src", "styles.css");
  const token = (name: string) =>
    new RegExp(`\\n  ${name}: ([^;]+);`).exec(stylesCss)?.[1];
  const declared = (selector: string) => {
    const at = startupCss.indexOf(`\n${selector} {`);
    expect(at, selector).toBeGreaterThan(-1);
    return startupCss.slice(at, startupCss.indexOf("}", at));
  };
  for (const [selector, declaration] of [
    [".startup-sidebar", `width: ${token("--workspace-navigation-width")};`],
    [".startup-sidebar", "padding: 0 8px;"],
    [".startup-nav-row", `height: ${token("--sidebar-row-height")};`],
    [".startup-nav ul", `gap: ${token("--sidebar-row-gap")};`],
    [".startup-sidebar-heading", `height: ${token("--sidebar-row-height")};`],
    [".startup-pane-header", `height: ${token("--pane-header-height")};`],
    [".startup-pane-header", "padding: 0 12px 0 16px;"],
  ] as const)
    expect(declared(selector), selector).toContain(declaration);
});
