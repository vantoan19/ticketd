/* global document, getComputedStyle, localStorage, window */
import assert from "node:assert/strict";
import { log } from "node:console";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import { chromium, webkit } from "playwright";
import { build, preview } from "vite";

// Clearer Chats rendered visual check: captures main Chat sub-agent groups,
// unified WaitingCards, white-paper sub-agent pages, Details following main vs
// sub-agent, folded turn reports, Edit-message branch banner, and Continues from
// back-links across 1440, 1280, and 480 px in light and dark themes.
const desktop = path.resolve(import.meta.dirname, "..");
const target = path.resolve(desktop, "../../target");
const { values } = parseArgs({
  options: {
    browser: { type: "string", default: "chromium" },
    output: { type: "string" },
  },
});
const browserType = { chromium, webkit }[values.browser];
assert(browserType, "Choose chromium or webkit");

const WIDTHS = [
  { width: 1440, height: 900 },
  { width: 1280, height: 800 },
  { width: 480, height: 800 },
];

async function openChatsView(page, width) {
  if (width <= 480) {
    await page.getByRole("button", { name: /^Open navigation/ }).click();
    const drawer = page.getByRole("dialog");
    await drawer.waitFor();
    await drawer.getByText("Chats", { exact: true }).click();
    await drawer.waitFor({ state: "hidden" });
    return;
  }
  await page.getByText("Chats", { exact: true }).click();
}

async function openChat(page, title, width) {
  const escaped = title.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const row = page.getByRole("button", {
    name: new RegExp(`^${escaped}\\s*,`),
  });
  if (width <= 480 && !(await row.isVisible())) {
    const back = page
      .getByRole("button", { name: /^(Back to Chats|Chats)$/ })
      .first();
    if (await back.isVisible()) {
      await back.click();
    } else {
      await openChatsView(page, width);
    }
  }
  await row.waitFor();
  await row.click();
  await page.getByRole("heading", { name: title, exact: true }).waitFor();
}

async function assertNoOverflow(page, label) {
  const overflow = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    innerWidth: window.innerWidth,
  }));
  assert(
    overflow.scrollWidth <= overflow.innerWidth + 1,
    `${label}: horizontal overflow ${overflow.scrollWidth} > ${overflow.innerWidth}`,
  );
}

async function assertWhitePaper(page, selector, label) {
  const check = await page.evaluate((sel) => {
    const el = document.querySelector(sel);
    if (!el) return { found: false };
    const rootStyle = getComputedStyle(document.documentElement);
    const probe = document.createElement("div");
    probe.style.backgroundColor = "var(--surface)";
    document.body.appendChild(probe);
    const surfaceBg = getComputedStyle(probe).backgroundColor;
    probe.style.backgroundColor = "var(--well)";
    const wellBg = getComputedStyle(probe).backgroundColor;
    probe.style.backgroundColor = "var(--sheet)";
    const sheetBg = getComputedStyle(probe).backgroundColor;
    probe.remove();
    const bg = getComputedStyle(el).backgroundColor;
    return {
      found: true,
      bg,
      surfaceBg,
      wellBg,
      sheetBg,
      themeSurface: rootStyle.getPropertyValue("--surface").trim(),
    };
  }, selector);
  assert(check.found, `${label}: missing element ${selector}`);
  if (check.wellBg !== check.surfaceBg) {
    assert.notEqual(
      check.bg,
      check.wellBg,
      `${label}: ${selector} must not use var(--well) (${check.bg})`,
    );
  }
  if (check.sheetBg !== check.surfaceBg) {
    assert.notEqual(
      check.bg,
      check.sheetBg,
      `${label}: ${selector} must not use var(--sheet) (${check.bg})`,
    );
  }
  assert(
    check.bg === check.surfaceBg || check.bg === "rgba(0, 0, 0, 0)",
    `${label}: ${selector} expected white paper (${check.surfaceBg}) or transparent, got ${check.bg}`,
  );
}

async function ensureDetails(page, open) {
  const toggle = page.getByRole("button", { name: /^Details/ });
  const pressed = await toggle.getAttribute("aria-pressed");
  if ((open && pressed !== "true") || (!open && pressed === "true")) {
    await toggle.click();
  }
}

async function runViewport(page, capture, width) {
  const prefix = `${width}px`;
  await openChatsView(page, width);

  // 1. Main Chat with white-paper sub-agent group, unified strip, calmed composer & folded turn.
  await openChat(page, "Rate limit middleware", width);
  await page.locator(".chat-subagent-group").first().waitFor();
  await assertWhitePaper(
    page,
    ".chat-subagent-group",
    `${prefix} sub-agent group`,
  );
  // Clickable sub-agent name in approval card.
  await page
    .locator('[data-wait-card="approval"], [data-slot="alert"], .chat-request')
    .first()
    .waitFor();
  await assertNoOverflow(page, `${prefix} main`);
  await capture(`${prefix}-01-main-subagents-and-approval`);

  // Sub-agent strip popover check at 1440 px and 480 px.
  if (width === 1440 || width === 480) {
    const stripPill = page.getByRole("button", {
      name: /sub-agents? (?:needs you|working)/,
    });
    await stripPill.click();
    const popover = page.getByRole("dialog", { name: "Running sub-agents" });
    await popover.waitFor();
    await assertNoOverflow(page, `${prefix} sub-agent strip popover`);
    await capture(`${prefix}-01b-subagent-strip-popover`);
    await page.keyboard.press("Escape");
    await popover.waitFor({ state: "hidden" });
  }

  // Folded earlier turn summary assertion.
  const foldedTurn = page
    .locator("button.chat-worked, .chat-turn-fold")
    .first();
  if ((await foldedTurn.count()) > 0) {
    const foldText = await foldedTurn.textContent();
    assert(
      foldText?.includes("Claude Code"),
      `${prefix}: folded turn names harness`,
    );
    assert(
      foldText?.includes("failed"),
      `${prefix}: folded turn shows failed count`,
    );
  }

  // 2. White-paper sub-agent page (finished, with folded steps + Result card, no L1/telemetry/chips).
  await page
    .getByRole("button", { name: /^Sub-agent Audit webhook routes/ })
    .click();
  await page
    .getByRole("heading", { name: "Audit webhook routes", exact: true })
    .waitFor();
  await assertWhitePaper(
    page,
    ".chat-subagent-brief",
    `${prefix} sub-agent brief`,
  );
  assert.equal(
    await page.locator("[data-subagent-level]").count(),
    0,
    `${prefix}: no L1 badge on sub-agent page`,
  );
  assert.equal(
    await page.locator(".chat-subagent-telemetry").count(),
    0,
    `${prefix}: no telemetry bar on sub-agent page`,
  );
  const crumbs = page.getByRole("navigation", { name: "Conversation path" });
  await crumbs.getByText("Sub-agent", { exact: true }).waitFor();
  const align = await page.evaluate(() => {
    const brief = document
      .querySelector(".chat-subagent-brief")
      ?.getBoundingClientRect();
    const fold = document
      .querySelector(".chat-subagent-fold")
      ?.getBoundingClientRect();
    const card = document
      .querySelector(".chat-subagent-card")
      ?.getBoundingClientRect();
    if (!brief || !fold || !card) return null;
    return { briefLeft: brief.left, foldLeft: fold.left, cardLeft: card.left };
  });
  assert(align, `${prefix}: sub-agent brief/fold/card must render`);
  assert(
    Math.abs(align.foldLeft - align.briefLeft) <= 1 &&
      Math.abs(align.cardLeft - align.briefLeft) <= 1,
    `${prefix}: sub-agent fold (${align.foldLeft}) must align with brief (${align.briefLeft}) and card (${align.cardLeft})`,
  );
  await assertNoOverflow(page, `${prefix} sub-agent finished`);
  await capture(`${prefix}-03a-subagent-finished`);

  // Details following selected sub-agent (About this sub-agent, Files, Tickets with visible (in Trash)).
  await ensureDetails(page, true);
  if (width >= 1280) {
    const rail = page.locator(".rail-scroll[data-chat-rail]");
    await rail.waitFor();
    await rail.getByText("About this sub-agent").waitFor();
    await rail.getByText("(in Trash)").waitFor();
    await assertWhitePaper(
      page,
      ".rail-scroll[data-chat-rail]",
      `${prefix} sub-agent details`,
    );
    await assertNoOverflow(page, `${prefix} details sub-agent`);
    await capture(`${prefix}-04b-details-subagent`);
  } else {
    const drawer = page.getByRole("dialog", { name: "Details" });
    await drawer.waitFor();
    await drawer.getByText("About this sub-agent").waitFor();
    await drawer.getByText("(in Trash)").waitFor();
    await assertNoOverflow(page, `${prefix} details drawer`);
    await capture(`${prefix}-04b-details-subagent`);
    await page.keyboard.press("Escape");
    await drawer.waitFor({ state: "hidden" });
  }

  // Return to main Chat and capture Details following main Chat on wide screens.
  await page.keyboard.press("Escape");
  await page
    .getByRole("heading", { name: "Rate limit middleware", exact: true })
    .waitFor();
  if (width >= 1280) {
    await ensureDetails(page, true);
    const rail = page.locator(".rail-scroll[data-chat-rail]");
    await rail.waitFor();
    await assertNoOverflow(page, `${prefix} details main`);
    await capture(`${prefix}-04a-details-main`);
    await ensureDetails(page, false);
  }

  // 3. Sub-agent failed page check.
  await page
    .getByRole("button", { name: /^Sub-agent Run load soak check/ })
    .click();
  await page
    .getByRole("heading", { name: "Run load soak check", exact: true })
    .waitFor();
  await assertNoOverflow(page, `${prefix} sub-agent failed`);
  await capture(`${prefix}-03b-subagent-failed`);
  await page.keyboard.press("Escape");
  await page
    .getByRole("heading", { name: "Rate limit middleware", exact: true })
    .waitFor();

  // 4. Unified usage-limit WaitingCard (Resets … right, Check again left / Continue at … right) -> scheduled quiet line.
  await openChat(page, "Quota pause check", width);
  const limitCard = page.locator('[data-wait-card="limit"]');
  await limitCard.waitFor();
  const ageText =
    (await limitCard.locator(".chat-request-age").textContent()) ?? "";
  assert(
    ageText.includes("Resets "),
    `${prefix}: usage limit header time slot must contain Resets …, got "${ageText}"`,
  );
  const descText =
    (await limitCard
      .locator('[data-slot="alert-description"]')
      .textContent()) ?? "";
  assert(
    !descText.includes("Resets "),
    `${prefix}: usage limit description must not duplicate Resets …`,
  );
  const footerPad = await limitCard.evaluate((el) => {
    const actions = el.querySelector(
      '[data-slot="alert-actions"][data-layout="footer"]',
    );
    if (!actions) return null;
    const style = getComputedStyle(actions);
    return { left: style.paddingLeft, right: style.paddingRight };
  });
  assert.deepEqual(
    footerPad,
    { left: "16px", right: "16px" },
    `${prefix}: usage limit F2 footer padding must align at 16px`,
  );
  await assertNoOverflow(page, `${prefix} usage limit`);
  await capture(`${prefix}-02b-usage-limit-card`);
  await limitCard.getByRole("button", { name: /^Continue / }).click();
  const scheduled = page.locator("[data-continue-scheduled]");
  await scheduled.waitFor();
  await scheduled.getByRole("button", { name: "Cancel" }).waitFor();
  const scheduledGap = await scheduled.evaluate((el) => {
    const trayTop = el.closest(".chat-tray-top");
    return trayTop ? getComputedStyle(trayTop).marginBottom : "";
  });
  assert.equal(
    scheduledGap,
    "8px",
    `${prefix}: scheduled continuation row must reserve 8px above composer`,
  );
  await assertNoOverflow(page, `${prefix} scheduled continue`);
  await capture(`${prefix}-02c-scheduled-continue`);
  await scheduled.getByRole("button", { name: "Cancel" }).click();
  await limitCard.waitFor();

  // 5. Edit earlier message branch banner + Continues from back-link.
  await openChat(page, "Payment retries", width);
  await page.getByRole("button", { name: "Edit message" }).first().click();
  await page
    .getByText(
      "Sending starts a new Chat from here. This Chat and your files stay as they are.",
    )
    .waitFor();
  const bannerStyle = await page.evaluate(() => {
    const banner = document.querySelector(".chat-branch-banner");
    const composer = document.querySelector(".chat-composer");
    if (!banner || !composer) return null;
    const b = getComputedStyle(banner);
    const c = getComputedStyle(composer);
    return {
      bg: b.backgroundColor,
      bTL: b.borderTopLeftRadius,
      bTR: b.borderTopRightRadius,
      cTL: c.borderTopLeftRadius,
      cTR: c.borderTopRightRadius,
    };
  });
  assert(bannerStyle, `${prefix}: branch banner and composer must exist`);
  assert.equal(
    bannerStyle.bg,
    "rgba(0, 0, 0, 0)",
    `${prefix}: branch banner must stay transparent so composer ring isn't clipped`,
  );
  assert.equal(
    bannerStyle.bTL,
    bannerStyle.cTL,
    `${prefix}: branch banner top-left radius must match composer`,
  );
  assert.equal(
    bannerStyle.bTR,
    bannerStyle.cTR,
    `${prefix}: branch banner top-right radius must match composer`,
  );
  await assertNoOverflow(page, `${prefix} edit branch banner`);
  await capture(`${prefix}-05a-edit-branch-banner`);
  // Trigger WaitingCard footer (editingBranch.error) to verify F2 edge-to-edge hairline.
  await page.evaluate(() => {
    window.clearerChats.failNextBranch = true;
  });
  await page.getByRole("button", { name: "Send in new Chat" }).click();
  const waitCard = page.locator('[data-wait-card="notice"]');
  await waitCard.waitFor();
  const waitFooter = await waitCard.evaluate((el) => {
    const footer = el.querySelector(".chat-request-footer");
    if (!footer) return null;
    const cardRect = el.getBoundingClientRect();
    const footRect = footer.getBoundingClientRect();
    const f = getComputedStyle(footer);
    return {
      edgeDeltaLeft: Math.abs(footRect.left - cardRect.left),
      edgeDeltaRight: Math.abs(footRect.right - cardRect.right),
      padLeft: f.paddingLeft,
      padRight: f.paddingRight,
    };
  });
  assert(waitFooter, `${prefix}: WaitingCard footer must render`);
  assert(
    waitFooter.edgeDeltaLeft <= 1 && waitFooter.edgeDeltaRight <= 1,
    `${prefix}: WaitingCard footer must span edge-to-edge, got ${JSON.stringify(waitFooter)}`,
  );
  assert.equal(
    waitFooter.padLeft,
    "16px",
    `${prefix}: WaitingCard footer paddingLeft must be 16px`,
  );
  await capture(`${prefix}-05c-wait-card-footer`);
  await waitCard.getByRole("button", { name: "Dismiss" }).click();
  await page.getByRole("button", { name: "Cancel editing" }).click();

  await openChat(page, "Payment retries (jitter)", width);
  await page
    .getByRole("button", { name: "Continues from Payment retries" })
    .waitFor();
  await assertNoOverflow(page, `${prefix} continues from`);
  await capture(`${prefix}-05b-continues-from`);

  // On 480 px, also verify sub-agent model suffix hides cleanly and right slot stays on line 1.
  if (width === 480) {
    await openChat(page, "Rate limit middleware", width);
    const check480 = await page.evaluate(() => {
      const el = document.querySelector(
        ".chat-subagent-row .chat-subagent-model",
      );
      const wrapped = [];
      for (const row of document.querySelectorAll(".chat-subagent-row")) {
        const sub = row
          .querySelector(".chat-subagent")
          ?.getBoundingClientRect();
        const right = row
          .querySelector(".chat-subagent-right")
          ?.getBoundingClientRect();
        if (sub && right && Math.abs(right.top - sub.top) >= sub.height) {
          wrapped.push({
            text: row.textContent?.slice(0, 40),
            subTop: sub.top,
            subHeight: sub.height,
            rightTop: right.top,
          });
        }
      }
      return {
        modelDisplay: el ? getComputedStyle(el).display : "none",
        wrapped,
      };
    });
    assert.equal(
      check480.modelDisplay,
      "none",
      "480px: sub-agent model metadata hides cleanly",
    );
    assert.deepEqual(
      check480.wrapped,
      [],
      `480px: .chat-subagent-right must stay on line 1, got ${JSON.stringify(check480.wrapped)}`,
    );
  }
}

await mkdir(target, { recursive: true });
const outputRoot = values.output
  ? path.resolve(values.output)
  : path.join(target, "clearer-chats-visual");
await mkdir(outputRoot, { recursive: true });

const outDir = await mkdtemp(path.join(target, "clearer-chats-assets-"));
let server, browser;
const results = [];
try {
  const configFile = path.join(desktop, "vite.config.ts");
  await build({
    root: desktop,
    configFile,
    logLevel: "error",
    build: { outDir, reportCompressedSize: false },
    plugins: [
      {
        name: "ticketd-clearer-chats-visual",
        transformIndexHtml: {
          order: "pre",
          handler: (html) =>
            html
              .replace("</head>", '<link rel="icon" href="data:,"></head>')
              .replace(
                'src="/src/main.tsx"',
                'src="/visual/clearer-chats-entry.tsx"',
              ),
        },
      },
    ],
  });
  server = await preview({
    root: desktop,
    configFile,
    logLevel: "warn",
    build: { outDir },
    preview: { host: "127.0.0.1", port: 0, strictPort: true },
  });
  const origin = "http://127.0.0.1:" + server.httpServer.address().port;
  browser = await browserType.launch();

  for (const theme of ["light", "dark"]) {
    for (const viewport of WIDTHS) {
      const context = await browser.newContext({
        viewport,
        colorScheme: theme,
        reducedMotion: "reduce",
        timezoneId: "UTC",
        locale: "en-US",
        serviceWorkers: "block",
      });
      const page = await context.newPage();
      const errors = [];
      page.on("console", (message) => {
        if (
          message.type() === "error" &&
          !/^ResizeObserver loop /.test(message.text())
        )
          errors.push(message.text());
      });
      page.on("pageerror", (error) => {
        if (!/^ResizeObserver loop /.test(error.message))
          errors.push(
            error.stack
              ? `${error.stack} ${JSON.stringify(error.issues ?? "")}`
              : error.message,
          );
      });
      const shots = [];
      const themeDir = path.join(outputRoot, theme);
      await mkdir(themeDir, { recursive: true });
      try {
        await page.clock.setFixedTime(new Date("2026-11-28T16:00:00Z"));
        await context.addInitScript((currentTheme) => {
          localStorage.setItem(
            "ticketd.preferences",
            JSON.stringify({
              theme: currentTheme,
              setupHidden: true,
              firstRunComplete: true,
            }),
          );
        }, theme);
        await page.goto(origin, { waitUntil: "load" });
        await page.getByRole("main").waitFor();
        assert.equal(
          await page.locator("html").getAttribute("data-theme"),
          theme,
        );
        const capture = async (name) => {
          await page.mouse.move(0, 0);
          await page.evaluate(() => document.fonts.ready);
          const file = `${name}.png`;
          await page.screenshot({
            path: path.join(themeDir, file),
            animations: "disabled",
          });
          shots.push(`${theme}/${file}`);
          log(theme, file);
        };
        await runViewport(page, capture, viewport.width);
        assert.deepEqual(errors, [], "Browser errors");
        assert.deepEqual(
          await page.evaluate(() => window.unknownCommands),
          [],
          "Unseeded bridge commands",
        );
        results.push({ theme, width: viewport.width, shots });
      } catch (error) {
        await page
          .screenshot({
            path: path.join(themeDir, `${viewport.width}px-failure.png`),
            timeout: 3000,
          })
          .catch(() => {});
        throw new Error(
          `${theme} ${viewport.width}px failed` +
            (errors.length ? `: ${errors.join("\n")}` : ""),
          { cause: error },
        );
      } finally {
        await context.close();
      }
    }
  }
  await writeFile(
    path.join(outputRoot, "results.json"),
    JSON.stringify({ browser: values.browser, results }, null, 2),
  );
  log(
    `Clearer Chats visual check passed in ${values.browser}: ${results.length} runs`,
  );
} finally {
  await browser?.close();
  await server?.close();
  await rm(outDir, { recursive: true, force: true });
}
