import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";

// Guards shared rules in styles.css that features rely on outside their
// usual context (DESIGN.md sections 3 and 11). jsdom has no stylesheet
// cascade, so these read the rules themselves.

const css = readFileSync(join(__dirname, "..", "styles.css"), "utf8").replace(
  /\/\*[\s\S]*?\*\//g,
  "",
);
/** Splits a selector list on its top-level commas, not those inside :not(). */
function selectorList(text: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let current = "";
  for (const char of text) {
    if (char === "(") depth += 1;
    if (char === ")") depth -= 1;
    if (char === "," && depth === 0) {
      parts.push(current);
      current = "";
    } else current += char;
  }
  parts.push(current);
  return parts.map((part) => part.replace(/\s+/g, " ").trim());
}

const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((match) => ({
  selectors: selectorList(match[1] ?? ""),
  body: match[2] ?? "",
}));

it("loading skeletons respect the visibility of hidden layout reserves", () => {
  const patterns = readFileSync(
    join(__dirname, "..", "components", "ui", "patterns.css"),
    "utf8",
  );
  const animation = patterns.match(
    /@keyframes skeleton-appear\s*\{([\s\S]*?)\n\}/,
  );
  expect(animation).not.toBeNull();
  expect(animation?.[1]).not.toMatch(/visibility\s*:/);
});

it("styles a record link wherever it is used, not only inside Markdown", () => {
  // The attachment preview is portalled outside .markdown-document, so its
  // "Used in" links rendered as bare centred buttons (shell AT-11). RecordLink
  // carries its own rule in record-link.css, not a Markdown descendant.
  const recordLinkCss = readFileSync(
    join(__dirname, "..", "components", "ui", "record-link.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const link = [...recordLinkCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)].find(
    (match) => selectorList(match[1] ?? "").includes(".ui-record-link"),
  );
  expect(link?.[2]).toMatch(/text-decoration:\s*underline/);
});

it("draws only text-like inputs as 40px fields", () => {
  // Radios were 40px tall boxes with a surface fill (chat CH-42).
  const fields = rules.filter(
    (rule) =>
      rule.selectors.some((part) => part.startsWith("input:")) &&
      /(?:^|;)\s*(?:height|padding|background):/.test(rule.body),
  );
  expect(fields.length).toBeGreaterThan(0);
  for (const rule of fields)
    for (const part of rule.selectors.filter((p) => p.startsWith("input:")))
      for (const type of ["checkbox", "radio", "range", "file"])
        expect(part, part).toContain(`[type="${type}"]`);
});

it("gives unclassed text in the body and every overlay the working role", () => {
  const base = rules.find((rule) =>
    ["body", ".ui-dialog", ".ui-popover", ".ui-menu"].every((selector) =>
      rule.selectors.includes(selector),
    ),
  );
  expect(base?.body).toContain("font-size: var(--text-ui)");
  expect(base?.body).toContain("line-height: var(--text-ui-line)");
});

it("inline button key hints keep the caption role and full destructive contrast", () => {
  const hint = rules.find((rule) =>
    rule.selectors.includes(".ui-button-key-hint"),
  );
  expect(hint?.body).toContain("font-family: var(--font-mono)");
  expect(hint?.body).toContain("font-size: var(--text-caption)");
  expect(hint?.body).toContain("background: transparent");
  expect(hint?.body).toContain("box-shadow: none");

  const primary = rules.find((rule) =>
    rule.selectors.includes(".ui-button-primary .ui-button-key-hint"),
  );
  expect(primary?.body).toContain("color-mix(in srgb, currentColor");

  for (const variant of ["destructive", "ghost-destructive"]) {
    const destructive = rules.find((rule) =>
      rule.selectors.includes(`.ui-button-${variant} .ui-button-key-hint`),
    );
    expect(destructive?.body).toMatch(/\bcolor:\s*inherit\s*;/);
  }
});

it("CardFooter uses the transparent F2 Edge-to-Edge Hairline footer contract", () => {
  const cardCss = readFileSync(
    join(__dirname, "..", "components", "ui", "card.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const cardRules = [...cardCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(
    (match) => ({
      selectors: selectorList(match[1] ?? ""),
      body: match[2] ?? "",
    }),
  );
  const footer = cardRules.find((rule) =>
    rule.selectors.includes(".ui-card-footer"),
  );
  expect(footer?.body).toContain("background: transparent");
  expect(footer?.body).toContain("inset 0 1px 0 var(--group-hairline)");
  expect(footer?.body).toContain("padding: 10px 16px");

  const wide = cardRules.find((rule) =>
    rule.selectors.includes('.ui-card-footer[data-size="wide"]'),
  );
  expect(wide?.body).toContain("padding: 11px 20px");

  const trailing = rules.find((rule) =>
    rule.selectors.includes(".ui-footer-trailing"),
  );
  expect(trailing?.body).toContain("margin-inline-start: auto");
});

it("PopoverFooter uses the transparent F2 Edge-to-Edge Hairline contract for actions", () => {
  const popoverCss = readFileSync(
    join(__dirname, "..", "components", "ui", "popover-footer.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const popoverRules = [...popoverCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(
    (match) => ({
      selectors: selectorList(match[1] ?? ""),
      body: match[2] ?? "",
    }),
  );

  const base = popoverRules.find((rule) =>
    rule.selectors.includes(".ui-popover-footer"),
  );
  expect(base?.body).toContain("background: transparent");
  expect(base?.body).toContain("inset 0 1px 0 var(--group-hairline)");

  const actions = popoverRules.find((rule) =>
    rule.selectors.includes('.ui-popover-footer[data-variant="actions"]'),
  );
  expect(actions?.body).toContain("flex-direction: row");
  expect(actions?.body).toContain("padding: 10px 16px");
});

it("searchable picker inputs use a 36px hairline-separated search row and the palette uses 52px", () => {
  const commandCss = readFileSync(
    join(__dirname, "..", "components", "ui", "command.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const commandRules = [...commandCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(
    (match) => ({
      selectors: selectorList(match[1] ?? ""),
      body: match[2] ?? "",
    }),
  );
  const wrapper = commandRules.find((rule) =>
    rule.selectors.includes('[data-slot="command-input-wrapper"]'),
  );
  expect(wrapper?.body).toContain("height: 36px");
  expect(wrapper?.body).toContain("box-shadow: 0 1px var(--group-hairline)");

  const input = commandRules.find((rule) =>
    rule.selectors.includes('[data-slot="command-input"]'),
  );
  expect(input?.body).toContain("height: 36px");

  const paletteWrapper = commandRules.find((rule) =>
    rule.selectors.includes(
      '[data-variant="palette"] [data-slot="command-input-wrapper"]',
    ),
  );
  expect(paletteWrapper?.body).toContain("height: 52px");
});

it("FloatingPromptCard uses the elevated popover surface tokens", () => {
  const promptCss = readFileSync(
    join(__dirname, "..", "components", "ui", "floating-prompt-card.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const promptRules = [...promptCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(
    (match) => ({
      selectors: selectorList(match[1] ?? ""),
      body: match[2] ?? "",
    }),
  );

  const card = promptRules.find((rule) =>
    rule.selectors.includes(".ui-floating-prompt-card"),
  );
  expect(card?.body).toContain("background: var(--popover)");
  expect(card?.body).toContain("border-radius: var(--radius-panel)");
  expect(card?.body).toContain("box-shadow: var(--shadow-menu)");
});

it("DialogShell uses the transparent F2 Edge-to-Edge Hairline footer and 1px compact header hairline", () => {
  const footer = rules.find((rule) =>
    rule.selectors.includes(".dialog-shell-footer"),
  );
  expect(footer?.body).toContain("background: transparent");
  expect(footer?.body).toContain("border-top: 1px solid var(--group-hairline)");
  expect(footer?.body).toContain("padding: 12px 16px");

  const compactHeader = rules.find((rule) =>
    rule.selectors.includes(".dialog-shell-compact-header"),
  );
  expect(compactHeader?.body).toContain("inset 0 -1px 0 var(--group-hairline)");
});

it("floating bars share --popover, 12px panel corners, 1px --group-hairline vertical dividers, and 14px icons", () => {
  const editTools = rules.find((rule) =>
    rule.selectors.includes(".floating-edit-tools"),
  );
  expect(editTools?.body).toContain("1px solid var(--group-hairline)");

  const ticketChats = readFileSync(
    join(__dirname, "..", "features", "chats", "ticket-chats.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const addBar = /\.add-to-chat-bar\s*\{([^}]*)\}/.exec(ticketChats)?.[1] ?? "";
  expect(addBar).toContain("padding: 4px");
  expect(ticketChats).toContain(
    '@import "../../components/ui/surface-roles/chats-ticket-chats.css"',
  );
  const selectionRoles = readFileSync(
    join(__dirname, "..", "components/ui/surface-roles/chats-ticket-chats.css"),
    "utf8",
  );
  const selectionSurface = [
    ...selectionRoles.matchAll(/([^{}]+)\{([^{}]*)\}/g),
  ].find((match) => {
    const selectors = selectorList(match[1] ?? "");
    return (
      selectors.includes(".add-to-chat-bar") &&
      selectors.includes(".add-to-chat-hint")
    );
  });
  expect(selectionSurface?.[2]).toContain("background: var(--popover)");
  expect(selectionSurface?.[2]).toContain("border-radius: var(--radius-panel)");

  const ledger = readFileSync(
    join(__dirname, "..", "components", "ui", "ledger.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  expect(ledger).toMatch(
    /\.bulk-divider\s*\{[^}]*background:\s*var\(--group-hairline\)/,
  );

  const editorRoles = readFileSync(
    join(
      __dirname,
      "..",
      "components",
      "ui",
      "surface-roles",
      "markdown-markdown-editor.css",
    ),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  expect(editorRoles).toMatch(
    /\.editor-bubble-divider\s*\{[^}]*background:\s*var\(--group-hairline\)/,
  );
});

it("SheetFooter uses the transparent F2 Edge-to-Edge Hairline contract and nav sheet preserves 280px geometry", () => {
  const sheetFooter = rules.find((rule) =>
    rule.selectors.includes(".ui-sheet-footer"),
  );
  expect(sheetFooter?.body).toContain("background: transparent");
  expect(sheetFooter?.body).toContain("inset 0 1px 0 var(--group-hairline)");
  expect(sheetFooter?.body).toContain("padding: 11px 20px");

  const navSheet = rules.find((rule) =>
    rule.selectors.includes('.ui-sheet[data-size="nav"]'),
  );
  expect(navSheet?.body).toContain("width: min(280px, calc(100vw - 32px))");
});

it("Settings and summary cards use paper surfaces, recessed footers, and quiet support icons", () => {
  const settingsRoles = readFileSync(
    join(
      __dirname,
      "..",
      "components",
      "ui",
      "surface-roles",
      "settings-layout-settings-layout.css",
    ),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const settingsRules = [
    ...settingsRoles.matchAll(/([^{}]+)\{([^{}]*)\}/g),
  ].map((match) => ({
    selectors: selectorList(match[1] ?? ""),
    body: match[2] ?? "",
  }));
  const footer = settingsRules.find((rule) =>
    rule.selectors.includes(".settings-list-footer"),
  );
  expect(footer?.body).toContain("background: var(--recessed)");
  expect(footer?.body).not.toContain("--footer-band");

  const supportCss = readFileSync(
    join(__dirname, "..", "features", "settings", "pages", "support-cards.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  expect(supportCss).toContain("color: var(--icon-foreground)");
  expect(supportCss).not.toContain("--status-blocked");

  const cardCss = readFileSync(
    join(__dirname, "..", "components", "ui", "card.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const cardRules = [...cardCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(
    (match) => ({
      selectors: selectorList(match[1] ?? ""),
      body: match[2] ?? "",
    }),
  );
  const summary = cardRules.find((rule) =>
    rule.selectors.includes(".ui-card-summary"),
  );
  expect(summary?.body).toContain("background: var(--card)");
  expect(summary?.body).toContain("border-radius: var(--radius-card)");
  expect(summary?.body).toContain("box-shadow: var(--shadow-card)");
  expect(
    cardRules.find((rule) =>
      rule.selectors.includes(".ui-card-footer-summary"),
    ),
  ).toBeUndefined();
});

it("CommandPalette uses a transparent hairline footer and Geist shortcuts, and AttachmentPreview uses group-hairline dividers", () => {
  const commandCss = readFileSync(
    join(__dirname, "..", "components", "ui", "command.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const commandRules = [...commandCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(
    (match) => ({
      selectors: selectorList(match[1] ?? ""),
      body: match[2] ?? "",
    }),
  );
  const paletteFooter = commandRules.find((rule) =>
    rule.selectors.includes(".ui-palette-footer"),
  );
  expect(paletteFooter?.body).toContain("height: 40px");
  expect(paletteFooter?.body).toContain("background: transparent");
  expect(paletteFooter?.body).toContain(
    "border-top: 1px solid var(--group-hairline)",
  );
  expect(paletteFooter?.body).not.toContain("--footer-band");

  const paletteShortcut = commandRules.find((rule) =>
    rule.selectors.includes(
      '[data-variant="palette"] [data-slot="command-shortcut"]',
    ),
  );
  expect(paletteShortcut?.body).toContain("font-family: inherit");

  const previewRoles = readFileSync(
    join(
      __dirname,
      "..",
      "components",
      "ui",
      "surface-roles",
      "attachments-attachment-preview.css",
    ),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  expect(previewRoles).toMatch(
    /\.attachment-preview-browse::after\s*\{[^}]*background:\s*var\(--group-hairline\)/,
  );
});

it("quiet overlay scrollbars (.q-scroll) hide the thumb at rest without disabling WebKit rules via scrollbar-width", () => {
  const thumbRest = rules.find((rule) =>
    rule.selectors.includes(".q-scroll::-webkit-scrollbar-thumb"),
  );
  expect(thumbRest?.body).toContain("var(--scrollbar-thumb-idle)");

  const thumbReveal = rules.find(
    (rule) =>
      rule.selectors.includes(".q-scroll:hover::-webkit-scrollbar-thumb") &&
      rule.selectors.includes(
        ".q-scroll.is-scrolling::-webkit-scrollbar-thumb",
      ),
  );
  expect(thumbReveal?.body).toContain("var(--scrollbar-thumb-hover)");

  const thumbHover = rules.find((rule) =>
    rule.selectors.includes(".q-scroll::-webkit-scrollbar-thumb:hover"),
  );
  expect(thumbHover?.body).toContain("var(--scrollbar-thumb-active)");

  const scrollbarRules = rules.filter((rule) =>
    rule.selectors.some(
      (selector) =>
        selector.includes(".q-scroll") ||
        selector.includes("-webkit-scrollbar"),
    ),
  );
  expect(scrollbarRules.length).toBeGreaterThan(0);
  for (const rule of scrollbarRules) {
    expect(rule.body).not.toMatch(/\bscrollbar-(?:width|color)\s*:/);
  }
});

it("a quiet scrollbar's states also change the scroller itself", () => {
  // Chromium draws a thumb again only then: without it the thumb stayed hidden under the
  // pointer, and stayed drawn after focus had left the sidebar.
  const states = rules
    .flatMap((rule) => rule.selectors)
    .filter((selector) =>
      /(?::hover|:focus-within\)|\.is-scrolling)::-webkit-scrollbar-thumb$/.test(
        selector,
      ),
    )
    .map((selector) => selector.replace("::-webkit-scrollbar-thumb", ""));
  expect(states).toEqual([
    ".q-scroll:hover",
    ".q-scroll.is-scrolling",
    ".sidebar-body:is(:hover, :focus-within)",
  ]);
  const changed = rules.find((rule) => rule.body.includes("column-rule-color"));
  expect(changed?.selectors).toEqual(states);
});

it("never reads the whole page with :has() to style something inside it", () => {
  // One such rule made the browser restyle most of the page whenever any
  // element was added: over 1,000 elements, four times for each opened file.
  // Mark the body instead, as `data-dialog-open` and `data-ctx-open` do.
  const src = join(__dirname, "..");
  const pageWide = readdirSync(src, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".css"))
    .flatMap((file) => {
      let text = readFileSync(join(src, file), "utf8").replace(
        /\/\*[\s\S]*?\*\//g,
        "",
      );
      // Drops what is in brackets, so only the selector's own steps are left.
      while (/\([^()]*\)/.test(text)) text = text.replace(/\([^()]*\)/g, "");
      return [...text.matchAll(/([^{}]+)\{/g)]
        .flatMap((match) => selectorList(match[1] ?? ""))
        .filter((part) =>
          /^(?:html|body|:root|#root|\.workspace)(?![\w-])\S*:has\b\S*\s+\S/.test(
            part,
          ),
        )
        .map((part) => `${file}: ${part}`);
    });
  expect(pageWide).toEqual([]);
});

// `ticketd plugin add` and `ticketd source extension link` ask before Settings
// has loaded a stylesheet, so what they draw has to bring its own.
it.each([
  ["layout/SettingsList.tsx", ["settings-layout.css"]],
  ["layout/SettingsSection.tsx", ["settings-layout.css"]],
  [
    "plugins/PluginFolderContents.tsx",
    ["settings.css", "custom-source.css", "plugins.css"],
  ],
  ["sources/custom-source.tsx", ["settings.css", "custom-source.css"]],
])("settings/%s imports the styles it uses", (file, sheets) => {
  const source = readFileSync(
    join(__dirname, "..", "features", "settings", file),
    "utf8",
  );
  expect(
    [...source.matchAll(/^import "[^"]*?([\w-]+\.css)";$/gm)].map(
      ([, sheet]) => sheet,
    ),
  ).toEqual(sheets);
});
