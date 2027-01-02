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
  { width: 480, height: 600 },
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

async function assertBackground(locator, token, label) {
  const { actual, expected } = await locator.evaluate((element, role) => {
    const probe = document.createElement("span");
    probe.style.backgroundColor = `var(${role})`;
    element.append(probe);
    const expected = getComputedStyle(probe).backgroundColor;
    probe.remove();
    return { actual: getComputedStyle(element).backgroundColor, expected };
  }, token);
  assert(
    actual === expected ||
      (token === "--surface" && actual === "rgba(0, 0, 0, 0)"),
    `${label}: expected var(${token}) (${expected}), got ${actual}`,
  );
}

async function assertInsetFooter(card, selector, label) {
  const insets = await card.evaluate((element, footerSelector) => {
    const footer = element.querySelector(footerSelector);
    if (!footer) return null;
    const cardBox = element.getBoundingClientRect();
    const footerBox = footer.getBoundingClientRect();
    return {
      left: footerBox.left - cardBox.left,
      right: cardBox.right - footerBox.right,
      bottom: cardBox.bottom - footerBox.bottom,
      topBorder: getComputedStyle(footer).borderTopWidth,
    };
  }, selector);
  assert(insets, `${label}: footer must render`);
  assert(
    [insets.left, insets.right, insets.bottom].every(
      (inset) => Math.abs(inset - 16) <= 0.5,
    ),
    `${label}: footer requires 16px side and bottom insets, got ${JSON.stringify(insets)}`,
  );
  assert.equal(insets.topBorder, "0px", `${label}: footer has no top rule`);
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
  await assertBackground(
    page.locator(".chat-subagent-group").first(),
    "--surface",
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

  // The collapsed turn shows its failed count and describes the Harness and time.
  await page
    .getByRole("button", {
      name: / · 1 failed$/,
      expanded: false,
      description: /^Claude Code · Worked for /,
    })
    .waitFor();

  // 2. White-paper sub-agent page (finished, with folded steps + Result card, no L1/telemetry/chips).
  await page
    .getByRole("button", { name: /^Sub-agent Audit webhook routes/ })
    .click();
  await page
    .getByRole("heading", { name: "Audit webhook routes", exact: true })
    .waitFor();
  const brief = page.locator(".chat-subagent-brief");
  await brief.getByText("Asked by the main agent", { exact: true }).waitFor();
  await assertBackground(brief, "--well", `${prefix} sub-agent brief`);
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
  const [briefBox, foldBox, resultBox] = await Promise.all([
    brief.boundingBox(),
    page
      .getByRole("button", { name: /^6 steps · 2 files changed/ })
      .boundingBox(),
    page
      .getByRole("region", { name: "Result, sent to the main agent" })
      .boundingBox(),
  ]);
  assert(
    briefBox && foldBox && resultBox,
    `${prefix}: sub-agent brief, fold and result must render`,
  );
  assert(
    Math.abs(foldBox.x - resultBox.x) <= 1,
    `${prefix}: sub-agent Steps fold and result must share the left edge`,
  );
  assert(
    Math.abs(briefBox.x + briefBox.width - resultBox.x - resultBox.width) <=
      1 && briefBox.width <= Math.min(resultBox.width * 0.82, 620) + 1,
    `${prefix}: sub-agent brief must fit against the reading column’s right edge`,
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
    await assertBackground(rail, "--surface", `${prefix} sub-agent details`);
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
  await assertInsetFooter(
    limitCard,
    '[data-slot="alert-actions"][data-layout="footer"]',
    `${prefix} usage limit`,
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
  // Trigger a save failure to verify the notice’s inset actions.
  await page.evaluate(() => {
    window.clearerChats.failNextBranch = true;
  });
  await page.getByRole("button", { name: "Send in new Chat" }).click();
  const waitCard = page.locator('[data-wait-card="notice"]');
  await waitCard.waitFor();
  await assertInsetFooter(
    waitCard,
    ".chat-request-footer",
    `${prefix} edit branch notice`,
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

  // At 480px, model metadata stays available to assistive technology without
  // taking row space, and the time and status stay on the first line.
  if (width === 480) {
    await openChat(page, "Rate limit middleware", width);
    await page
      .getByRole("button", {
        name: /^Sub-agent Check limiter bypasses/,
        description: /Claude Haiku 5\.5/,
      })
      .waitFor();
    const check480 = await page.evaluate(() => {
      const visibleModels = [];
      const wrapped = [];
      for (const row of document.querySelectorAll(".chat-subagent-row")) {
        const model = row.querySelector(".chat-subagent-model");
        const modelBox = model?.getBoundingClientRect();
        if (modelBox && (modelBox.width > 1 || modelBox.height > 1)) {
          visibleModels.push(model.textContent);
        }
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
      return { visibleModels, wrapped };
    });
    assert.deepEqual(
      check480.visibleModels,
      [],
      "480px: sub-agent model metadata hides cleanly",
    );
    assert.deepEqual(
      check480.wrapped,
      [],
      `480px: .chat-subagent-right must stay on line 1, got ${JSON.stringify(check480.wrapped)}`,
    );
  }

  await openChat(page, "Payment retries (jitter)", width);
  const lineLink = page.getByRole("button", {
    name: "src/stall.ts:50",
    exact: true,
  });
  const scratch = page.getByRole("button", {
    name: "Open /tmp/retries.txt",
    exact: true,
  });
  await scratch.evaluate((button) => button.click());
  assert.equal(
    await page.evaluate(() => window.clearerChats.openedPath),
    undefined,
  );
  await scratch.focus();
  await page.keyboard.press("Enter");
  await page.getByText("Retry succeeded after 30 seconds.").waitFor();
  assert.equal(
    await page.evaluate(() => window.clearerChats.openedPath),
    "/tmp/retries.txt",
  );
  await assertNoOverflow(page, `${prefix} outside file`);
  await capture(`${prefix}-06a-scratch-preview`);
  await page.keyboard.press("Escape");
  await lineLink.focus();
  await page.keyboard.press("Enter");
  const line = page
    .locator('[aria-current="location"]')
    .filter({ hasText: "checkoutDeadline" });
  await line.waitFor({ timeout: 6000 });
  const visible = await line.evaluate((element) => {
    const { left, top, width, height } = element.getBoundingClientRect();
    const center = document.elementFromPoint(
      left + width / 2,
      top + height / 2,
    );
    return element.contains(center);
  });
  assert(visible, `${prefix}: the linked line should be in view`);
  await assertNoOverflow(page, `${prefix} file preview`);
  await capture(`${prefix}-06-file-preview`);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: /^1 file changed\b/ }).click();
  const comparison = page.getByRole("region", {
    name: "Recorded file changes",
  });
  await comparison.waitFor();
  await assertBackground(comparison, "--surface", `${prefix} changes canvas`);
  for (const kind of ["remove", "add"]) {
    const row = comparison.locator(`.diff-line-row[data-kind="${kind}"]`);
    const geometry = await row.evaluate((line) => ({
      width: line.getBoundingClientRect().width,
      viewport: line.closest(".diff-review-scroller").clientWidth,
      color: getComputedStyle(line).backgroundColor,
      surface: getComputedStyle(line.closest(".diff-review-scroller"))
        .backgroundColor,
    }));
    assert(
      geometry.width >= geometry.viewport,
      `${prefix}: ${kind} row spans the canvas`,
    );
    assert.notEqual(geometry.color, geometry.surface);
    assert.notEqual(geometry.color, "rgba(0, 0, 0, 0)");
  }
  await capture(`${prefix}-06b-changes-canvas`);
  await page.getByRole("button", { name: "Last Turn", exact: true }).click();
  const earlier = page.getByRole("menuitemradio", {
    name: "Turn 1",
    exact: true,
  });
  await earlier.waitFor();
  await assertNoOverflow(page, `${prefix} comparison choices`);
  await capture(`${prefix}-07-comparison-choices`);
  await earlier.click();
  await page.getByText("Changed again in a later Turn").waitFor();
  const file = page.getByRole("button", {
    name: "Fold src/stall.ts",
    exact: true,
  });
  await file.focus();
  await page.keyboard.press("Enter");
  await page
    .getByRole("button", { name: "Unfold src/stall.ts", exact: true })
    .waitFor();
  await assertNoOverflow(page, `${prefix} earlier Turn comparison`);
  await capture(`${prefix}-08-comparison-earlier-turn`);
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
