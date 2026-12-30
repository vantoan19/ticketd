/* global document, getComputedStyle, localStorage, window */
import assert from "node:assert/strict";
import { log } from "node:console";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import { chromium, webkit } from "playwright";
import { build, preview } from "vite";

const desktop = path.resolve(import.meta.dirname, "..");
const target = path.resolve(desktop, "../../target");
const { values } = parseArgs({
  options: {
    browser: { type: "string", default: "chromium" },
    width: { type: "string", default: "1280" },
    output: { type: "string" },
  },
});
const width = Number(values.width);
const narrow = width <= 480;
const browserType = { chromium, webkit }[values.browser];
assert(browserType, "Choose chromium or webkit");
assert(
  [1280, 480, 390].includes(width),
  "Choose a 1280px, 480px or 390px viewport",
);

const named = (scope, role, name) =>
  scope.getByRole(role, { name, exact: true });
const button = (scope, name) => named(scope, "button", name);
const heading = (scope, name) => named(scope, "heading", name);
const text = (scope, name) => scope.getByText(name, { exact: true });

async function box(locator) {
  await locator.waitFor({ state: "visible" });
  const rect = await locator.boundingBox();
  assert(rect, "Expected a rendered box for " + locator);
  return rect;
}

function pixels(actual, expected, description) {
  assert(
    Math.abs(actual - expected) <= 0.5,
    description + ": expected " + expected + "px, got " + actual + "px",
  );
}

async function buttonStyle(locator, variant) {
  assert.equal(await locator.getAttribute("data-variant"), variant);
  assert.equal(await locator.getAttribute("data-size"), "sm");
  pixels((await box(locator)).height, 28, variant + " small button height");
  const shadow = await locator.evaluate(
    (node) => getComputedStyle(node).boxShadow,
  );
  if (variant === "outline")
    assert.notEqual(shadow, "none", "Outline button edge");
  else assert.equal(shadow, "none", "Ghost button edge");
}

async function dot(scope) {
  const size = await box(
    scope.locator('[data-slot="status-dot"][data-tone="positive"]'),
  );
  pixels(size.width, 6, "Positive status dot width");
  pixels(size.height, 6, "Positive status dot height");
}

async function editor(page, name) {
  const dialog = named(page, "dialog", name);
  await text(dialog, "Kept in Documents").waitFor();
  const size = await box(dialog);
  if (width === 1280) pixels(size.width, 760, "Instructions editor width");
  else
    assert(
      size.x >= 0 && size.x + size.width <= width,
      "Editor fits the narrow viewport",
    );
  const scrim = await page
    .locator('[data-slot="dialog-overlay"]')
    .evaluate((node) => {
      const token = document.createElement("span");
      token.style.backgroundColor = "var(--scrim-soft)";
      node.append(token);
      const appearance = {
        background: getComputedStyle(node).backgroundColor,
        softScrim: getComputedStyle(token).backgroundColor,
      };
      token.remove();
      return appearance;
    });
  assert.equal(
    scrim.background,
    scrim.softScrim,
    "Instructions editor soft scrim",
  );
  return dialog;
}

async function captureBackdropDims(page) {
  // The overlay only dims: the workspace behind Capture stays sharp.
  assert.deepEqual(
    await page
      .locator('[data-slot="dialog-overlay"][data-surface="modal-capture"]')
      .evaluate((node) => [
        getComputedStyle(node).backdropFilter,
        getComputedStyle(node).backgroundColor !== "rgba(0, 0, 0, 0)",
        getComputedStyle(document.getElementById("root")).filter,
      ]),
    ["none", true, "none"],
    "Modal Capture dims without a blur",
  );
}

async function focusedEditorFrame(page, dialog, capture) {
  const height = 560;
  await page.setViewportSize({ width, height });
  try {
    const body = named(dialog, "textbox", "Your thought rich text");
    await body.and(page.locator(":focus-visible")).waitFor();
    const frame = await body.evaluate((node) => {
      let viewport = node.parentElement;
      while (
        viewport &&
        !(
          viewport.scrollHeight > viewport.clientHeight &&
          /^(auto|scroll)$/.test(getComputedStyle(viewport).overflowY)
        )
      )
        viewport = viewport.parentElement;
      if (!viewport) return null;
      viewport.scrollTop = viewport.scrollHeight;
      const style = getComputedStyle(viewport);
      const bounds = viewport.getBoundingClientRect();
      return {
        outline: style.outlineStyle,
        width: style.outlineWidth,
        offset: style.outlineOffset,
        scrolled: viewport.scrollTop > 0,
        top: bounds.top,
        bottom: bounds.bottom,
      };
    });
    assert(frame?.scrolled, "The editor has a scrolled viewport");
    assert.equal(frame.outline, "solid", "Focus surrounds the visible editor");
    assert.equal(frame.width, "2px");
    assert.equal(frame.offset, "-2px");
    assert(
      frame.top > 0 && frame.bottom < height,
      "The focus frame fits in the window",
    );
    await capture("I-Guide-focus-scrolled");
  } finally {
    await page.setViewportSize({ width, height: 800 });
  }
}

async function rows(menu, role, names) {
  const items = menu.getByRole(role);
  await named(menu, role, names[0]).waitFor();
  assert.deepEqual(await items.allTextContents(), names);
  for (const name of names)
    pixels(
      (await box(named(menu, role, name))).height,
      28,
      name + " menu row height",
    );
}

async function statusLine(page, message) {
  const line = page.getByRole("status").filter({ hasText: message });
  await button(line, "Undo").waitFor();
  // Run the entrance animation while keeping the Undo timer far from expiry.
  await page.clock.runFor(500);
  assert.equal(
    await line.evaluate((node) => getComputedStyle(node).opacity),
    "1",
  );
  const status = await box(line);
  const pane = await box(page.getByRole("main"));
  await fontSmoothing(line);
  pixels(status.height, 40, "Status line height");
  pixels(
    status.x + status.width / 2,
    pane.x + pane.width / 2,
    "Status line centre",
  );
  pixels(
    pane.y + pane.height - status.y - status.height,
    8,
    "Status line bottom inset",
  );
}

async function captureTrash(page, capture, trash, board, restore, message) {
  // Pause before the write so Undo stays visible even on a busy runner.
  await page.clock.pauseAt((await page.evaluate(() => Date.now())) + 30_000);
  try {
    await trash.click();
    await restore.waitFor();
    await statusLine(page, message);
    await capture(board);
  } finally {
    await page.clock.resume();
  }
}

async function fontSmoothing(locator) {
  const smoothing = await locator.evaluate((node) => {
    const property = "-webkit-font-smoothing";
    return globalThis.CSS.supports(property, "antialiased")
      ? getComputedStyle(node).getPropertyValue(property)
      : null;
  });
  if (smoothing !== null)
    assert.equal(smoothing, "antialiased", "Settings font smoothing");
}

async function settings(page, section) {
  if (narrow) {
    await page.getByRole("button", { name: /, Settings sections/ }).click();
  }
  const nav = named(page, "navigation", "Settings sections");
  await nav.waitFor();
  await fontSmoothing(nav);
  await button(nav, section).click();
  const title = heading(page, section);
  await title.waitFor();
  await fontSmoothing(title);
}

async function instructionsLayout(page) {
  if (width !== 1280) return;
  const scroller = page.locator(".settings-page");
  const instructions = scroller
    .locator(".settings-shell")
    .filter({ has: heading(page, "Instructions") });
  const header = await box(instructions.locator(".settings-page-header"));
  const contentWidth = await scroller.evaluate((node) => node.clientWidth);
  const guide = named(instructions, "region", "Workflow guide");
  const topics = named(instructions, "region", "For specific work");
  const guideBounds = await box(guide);
  const topicBounds = await box(topics);
  pixels(header.width, 704, "Settings content measure");
  pixels(
    header.x + header.width / 2,
    (await box(scroller)).x + contentWidth / 2,
    "Settings column centre in the scroll area",
  );
  const panelBar = await box(instructions.locator(".settings-panel-bar"));
  pixels(header.y - panelBar.y - panelBar.height, 24, "Settings top padding");
  pixels(guideBounds.y - header.y - header.height, 20, "Guide section gap");
  pixels(
    topicBounds.y - guideBounds.y - guideBounds.height,
    28,
    "Topics section gap",
  );
  for (const section of [guide, topics]) {
    const sectionHeader = section.locator('[data-slot="section-header"]');
    const sectionHeading = await box(sectionHeader.getByRole("heading"));
    const sectionBounds = await box(sectionHeader);
    const list = await box(section.locator(".settings-list"));
    pixels(sectionHeading.x, header.x, "Settings section heading alignment");
    pixels(list.x, header.x, "Settings list alignment");
    pixels(list.width, header.width, "Settings list measure");
    pixels(
      list.y - sectionBounds.y - sectionBounds.height,
      8,
      "Settings list gap",
    );
  }
  pixels(
    (await box(guide.locator(".settings-list-row"))).height,
    56,
    "Guide row height",
  );
  const topicRows = topics.locator(".settings-list-row");
  assert.equal(await topicRows.count(), 8);
  for (const row of await topicRows.all()) {
    pixels((await box(row)).height, 56, "Topic row height");
  }
}

async function openNavigation(page) {
  if (narrow)
    await page.getByRole("button", { name: /^Open navigation/ }).click();
}

async function windowsCaption(page, capture) {
  // Windows has its own 32px title strip; the workspace starts under it.
  const strip = await box(page.locator(".window-bar"));
  pixels(strip.x, 0, "The title strip starts at the left edge");
  pixels(strip.y, 0, "The title strip is at the top of the window");
  pixels(strip.width, width, "The title strip crosses the window");
  pixels(strip.height, 32, "The title strip is 32px high");
  const caption = await box(page.locator(".window-controls"));
  pixels(caption.y, 0, "Caption buttons start at the top");
  pixels(caption.height, strip.height, "Caption buttons fill the strip");
  pixels(caption.x + caption.width, width, "Caption reaches the right edge");
  pixels(
    (await box(page.locator(".workspace"))).y,
    strip.height,
    "The workspace starts under the strip",
  );
  await heading(page, "All tickets").waitFor();
  await openNavigation(page);
  await page
    .getByRole("navigation", { name: "Workspace views" })
    .getByRole("button", { name: /^Chats\b/ })
    .click();
  if (narrow) await button(page, "New Chat").click();
  const header = page.locator("[data-chat-header]");
  const row = await box(header);
  pixels(row.height, 48, "The Chat header is 48px tall");
  assert(row.y >= strip.height, "The strip leaves the Chat header clear");
  await capture("windows-caption");
  if (narrow) await button(page, "Back to Chats").click();
  // Files has no sidebar row: it opens from the command palette.
  await page.keyboard.press("ControlOrMeta+k");
  await page.getByRole("option", { name: "Files", exact: true }).click();
  const files = page.locator(".attachment-list-pane header");
  const bar = await box(files);
  pixels(bar.height, 48, "The Files header is 48px tall");
  assert(bar.y >= strip.height, "The strip leaves the Files header clear");
  for (const action of ["Search files", "More library actions", "Add files"]) {
    const rect = await box(button(files, action));
    assert(rect.y >= strip.height, "Caption leaves " + action + " clear");
  }
  await capture("windows-caption-files");
}

async function emptyInstructions(page, capture) {
  await openNavigation(page);
  await page.getByRole("button", { name: /^Settings\b/ }).click();
  await settings(page, "Instructions");
  await text(page, "No workflow guide yet").waitFor();
  await button(page, "Write a guide").waitFor();
  await capture("I-Empty");
  await instructionsLayout(page);

  const group = named(page, "region", "Workflow guide");
  const guide = named(page, "dialog", "Workflow guide");
  await button(group, "Write a guide").click();
  await text(guide, "Active workflow guide").waitFor();
  await button(guide, "Workflow guide actions").click();
  await named(page, "menuitem", "Move to Trash").click();
  await button(group, "Restore").waitFor();
  await button(group, "New guide").click();
  await text(guide, "Active workflow guide").waitFor();
}

async function keepsGuideMenuOpenWhileEditorLoads(
  page,
  group,
  guide,
  menu,
  release,
) {
  try {
    await button(group, "Open").click();
    await text(guide, "Active workflow guide").waitFor();
    const body = named(guide, "textbox", "Your thought rich text");
    const actions = button(guide, "Workflow guide actions");
    await actions.click();
    await menu.waitFor();
    const focusedAction = await menu.evaluate((node) => {
      const active = document.activeElement;
      return node.contains(active) && active?.textContent;
    });
    assert(focusedAction, "Focus belongs to the open guide menu");
    assert.equal(await body.count(), 0, "Editor is still loading");
    release.resolve();
    await body.waitFor();
    // The editor's initial focus is scheduled for the frame after it mounts.
    await page.evaluate(
      () =>
        new Promise((done) =>
          window.requestAnimationFrame(() =>
            window.requestAnimationFrame(done),
          ),
        ),
    );
    await menu.waitFor({ timeout: 2000 });
    assert.equal(
      await menu.evaluate((node) => {
        const active = document.activeElement;
        return node.contains(active) && active?.textContent;
      }),
      focusedAction,
    );
    await page.keyboard.press("Escape");
    await menu.waitFor({ state: "hidden" });
    await button(guide, "Close").click();
    await guide.waitFor({ state: "hidden" });
  } finally {
    release.resolve();
  }
}

async function currentInstructions(page, capture, release) {
  const openSettings = page.getByRole("button", { name: /^Settings\b/ });
  await page.getByRole("main").waitFor();
  // The canvas's Start here board introduces the feature. In the app the
  // corresponding starting point is the Workspace with Settings available.
  await capture("Main");
  await openNavigation(page);
  await openSettings.click();
  await settings(page, "Chat apps");
  await text(named(page, "list", "Chat apps"), "Claude Code").waitFor();
  await capture("I-Agents");
  await settings(page, "Instructions");

  const group = named(page, "region", "Workflow guide");
  const newGuide = button(group, "New guide");
  await text(group, "Everyday workflow").waitFor();
  await capture("I-Try");
  await instructionsLayout(page);
  const sectionHeader = group.locator('[data-slot="section-header"]');
  await buttonStyle(button(sectionHeader, "New guide"), "ghost");

  const menu = page.getByRole("menu");
  const change = page.getByRole("button", {
    name: "Change",
    exact: true,
    includeHidden: true,
  });
  const choose = button(group, "Choose");
  const noGuide = named(menu, "menuitemradio", "No guide");
  await buttonStyle(change, "outline");
  const restingFill = await change.evaluate(
    (node) => getComputedStyle(node).backgroundColor,
  );
  await change.click();
  await menu.waitFor();
  await capture("I-Picker");
  assert.equal(await change.getAttribute("aria-expanded"), "true");
  assert.equal(
    await change.evaluate((node) => getComputedStyle(node).backgroundColor),
    restingFill,
    "The open workflow guide trigger keeps its outline surface away from the pointer",
  );
  await fontSmoothing(menu);
  const picker = await box(menu);
  pixels(picker.width, 220, "Workflow guide picker width");
  if (width === 1280) {
    const trigger = await box(change);
    pixels(
      picker.x + picker.width,
      trigger.x + trigger.width,
      "Picker right edge",
    );
    pixels(picker.y - trigger.y - trigger.height, 4, "Picker trigger gap");
  }
  await page.keyboard.press("Escape");
  await menu.waitFor({ state: "hidden" });
  await change.and(page.locator(":focus-visible")).waitFor();
  await change.press("Enter");
  await menu.getByRole("menuitemradio").and(page.locator(":focus")).waitFor();
  await rows(menu, "menuitemradio", [
    "Everyday workflow",
    "Revised workflow",
    "No guide",
  ]);
  assert.equal(
    await named(menu, "menuitemradio", "Everyday workflow").getAttribute(
      "aria-checked",
    ),
    "true",
  );
  const pickerSeparator = await box(menu.getByRole("separator"));
  assert(
    pickerSeparator.y >
      (await box(named(menu, "menuitemradio", "Revised workflow"))).y,
  );
  assert(pickerSeparator.y < (await box(noGuide)).y);
  await noGuide.click();
  await text(group, "No guide").waitFor();
  await choose.waitFor();
  await capture("I-Off");
  await choose.click();
  await named(menu, "menuitemradio", "Everyday workflow").click();

  const guide = named(page, "dialog", "Workflow guide");
  const topic = named(page, "dialog", "Instructions");
  await keepsGuideMenuOpenWhileEditorLoads(page, group, guide, menu, release);
  await button(group, "Open").click();
  await text(guide, "Active workflow guide").waitFor();
  await text(guide, "Ticket types").waitFor();
  await capture("I-Guide-popup");
  await editor(page, "Workflow guide");
  await captureBackdropDims(page);
  await dot(guide);
  await focusedEditorFrame(page, guide, capture);
  await button(guide, "Edit Markdown source").click();
  await named(guide, "textbox", "Your thought source")
    .and(page.locator(":focus"))
    .waitFor();
  await button(guide, "Use rich editor").click();
  await named(guide, "textbox", "Your thought rich text")
    .and(page.locator(":focus"))
    .waitFor();

  await button(guide, "Close").click();
  await guide.waitFor({ state: "hidden" });
  await change.click();
  await named(menu, "menuitemradio", "Revised workflow").click();
  await text(group, "Revised workflow").waitFor();
  await button(group, "Open").click();
  await text(guide, "Ticket types").waitFor();

  // The menu board shows the inactive guide after it was stopped.
  const guideActions = button(guide, "Workflow guide actions");
  await guideActions.click();
  await named(menu, "menuitem", "Stop using this guide").click();
  await button(guide, "Use this guide").waitFor();
  await guideActions.click();
  const trash = named(menu, "menuitem", "Move to Trash");
  await trash.waitFor();
  await capture("I-Guide-menu");
  await rows(menu, "menuitem", [
    "Use this guide",
    "Duplicate",
    "Open in Documents",
    "Move to Trash",
  ]);
  const separator = await box(menu.getByRole("separator"));
  assert(
    separator.y > (await box(named(menu, "menuitem", "Open in Documents"))).y,
  );
  assert(separator.y < (await box(trash)).y);
  assert.equal(await trash.getAttribute("data-variant"), "destructive");
  await page.keyboard.press("Escape");
  await menu.waitFor({ state: "hidden" });
  await button(guide, "Close").click();
  await guide.waitFor({ state: "hidden" });

  await choose.click();
  await named(menu, "menuitemradio", "Everyday workflow").click();
  await text(group, "Everyday workflow").waitFor();
  await button(group, "Open").click();
  await text(guide, "Ticket types").waitFor();
  await guideActions.click();
  await captureTrash(
    page,
    capture,
    trash,
    "I-Guide-trashed",
    text(group, "Everyday workflow was moved to Trash."),
    "Moved Everyday workflow to Trash",
  );
  await button(group, "Restore").click();
  await choose.click();
  await named(menu, "menuitemradio", "Everyday workflow").click();

  await button(page, "Open instructions for updates").click();
  await text(
    topic,
    "Post one when you start, find the cause, change direction, get stuck or hand off.",
  ).waitFor();
  await button(topic, "Instructions actions").click();
  const restoreTopic = button(page, "Restore instructions for updates");
  await captureTrash(
    page,
    capture,
    trash,
    "I-Topic-trashed",
    restoreTopic,
    "Moved Instructions for updates to Trash",
  );
  await restoreTopic.click();
  await button(page, "Open instructions for updates").waitFor();
  await page
    .getByRole("status")
    .filter({ hasText: "Restored Instructions for updates" })
    .waitFor({ state: "hidden" });

  await newGuide.click();
  await text(guide, "Tags").waitFor();
  await capture("I-New-guide");
  await editor(page, "Workflow guide");
  assert.equal(
    await named(guide, "textbox", "Title").inputValue(),
    "Untitled guide",
  );
  await button(guide, "Close").click();
  await guide.waitFor({ state: "hidden" });

  await button(page, "Add instructions for files").click();
  await heading(topic, "Instructions for files").waitFor();
  await text(
    topic,
    "Attach before and after screenshots for UI changes.",
  ).waitFor();
  await assertCaptureGuidance(topic);
  await capture("I-Topic-new");
  await editor(page, "Instructions");
  await text(
    topic,
    "Agents read these right before attaching files.",
  ).waitFor();
  await button(topic, "Close").click();
  await topic.waitFor({ state: "hidden" });

  await button(group, "Open").click();
  await text(guide, "Active workflow guide").waitFor();
  await guideActions.click();
  await trash.click();
  await button(group, "Restore").waitFor();
  await choose.click();
  await named(menu, "menuitemradio", "Revised workflow").click();
  await text(group, "Revised workflow").waitFor();
  await button(group, "Open").click();
  await text(guide, "Active workflow guide").waitFor();
  await guideActions.click();
  await named(menu, "menuitem", "Stop using this guide").click();
  await button(guide, "Use this guide").waitFor();
  await button(guide, "Close").click();
  await text(group, "No guide").waitFor();
  assert.equal(await button(group, "Restore").count(), 0);
}

async function documentsAndChat(page, capture) {
  await openNavigation(page);
  await button(page, "Documents").click();
  const openTickets = page.getByRole("button", { name: /^Open tickets\s*1$/ });
  const instructions = page.getByRole("button", { name: /^Instructions\s*4$/ });
  const unlinked = page.getByRole("button", {
    name: /^No Plan or ticket\s*1$/,
  });
  await instructions.waitFor();
  assert((await box(openTickets)).y < (await box(instructions)).y);
  assert((await box(instructions)).y < (await box(unlinked)).y);
  await button(page, "Everyday workflow").click();
  const meta = page.locator(".document-meta");
  await text(meta, "Active workflow guide").waitFor();
  await heading(page, "Ticket types").waitFor();
  await capture("I-Documents");
  if (width === 1280) {
    const listView = page.locator(".documents-list-view");
    const listHeader = listView.locator(".documents-list-head .ui-pane-header");
    const docBar = page.locator(".document-bar");
    await sameLine(listHeader, docBar, "Documents list and reader headers");
    assert.match(
      await listView.evaluate((node) => getComputedStyle(node).boxShadow),
      / -1px 0px 0px 0px inset$/,
      "Documents full-height divider between headers",
    );
    // The reader bar draws its hairline as an inset shadow, the list header as
    // a border: the same colour on the same pixel row.
    const rule = await listHeader.evaluate((node) => {
      const style = getComputedStyle(node);
      return [style.borderBottomWidth, style.borderBottomColor];
    });
    assert.equal(rule[0], "1px", "The Documents list header has a hairline");
    assert.equal(
      await docBar.evaluate((node) => getComputedStyle(node).boxShadow),
      rule[1] + " 0px -1px 0px 0px inset",
      "Documents header hairlines align without a 1px step",
    );
  }
  await dot(meta);

  if (narrow) await button(page, "Back to Documents").click();
  await openNavigation(page);
  await page
    .getByRole("navigation", { name: "Workspace views" })
    .getByRole("button", { name: /^Chats\b/ })
    .click();
  if (narrow) await button(page, "New Chat").click();
  const guideChip = button(page, "Guide: Everyday workflow");
  await guideChip.click();
  const popup = named(page, "dialog", "Workflow guide");
  const openGuide = button(popup, "Open guide");
  const openInstructions = button(popup, "Open Instructions");
  await openGuide.waitFor();
  await capture("I-New-chat");
  if (width === 1280)
    pixels((await box(popup)).width, 320, "New Chat guide popover width");
  await text(
    popup,
    "Workflow guide, sent with your first message. It isn't shown in the Chat.",
  ).waitFor();
  assert.equal(await openGuide.getAttribute("data-variant"), "default");
  assert.equal(await openGuide.getAttribute("data-size"), "compact");
  assert.equal(await openInstructions.getAttribute("data-variant"), "ghost");
  assert.equal(await openInstructions.getAttribute("data-size"), "compact");
  pixels((await box(openGuide)).height, 28, "New Chat guide primary height");
  pixels(
    (await box(openInstructions)).height,
    28,
    "New Chat guide utility height",
  );
  assert(
    (await box(openInstructions)).x < (await box(openGuide)).x,
    "New Chat guide utility precedes the primary",
  );
  pixels(
    (await box(openGuide)).y,
    (await box(openInstructions)).y,
    "New Chat guide buttons share a row",
  );
  await openGuide.click();
  await text(popup, "Active workflow guide").waitFor();
  await text(popup, "Ticket types").waitFor();
  await capture("I-Chat-guide");
  await editor(page, "Workflow guide");
  await dot(popup);
  await button(popup, "Close").click();
  await popup.waitFor({ state: "hidden" });

  if (narrow) await button(page, "Back to Chats").click();
  await page
    .getByRole("button", { name: /^The session expires while/ })
    .click();
  await page.getByRole("button", { name: /^Context window:/ }).click();
  const context = named(page, "dialog", "Chat context");
  const contextGuide = named(context, "region", "Workflow guide");
  await text(contextGuide, "Everyday workflow").waitFor();
  await text(
    contextGuide,
    "Workflow guide, sent with the first message.",
  ).waitFor();
  await capture("I-Chat-context");
  const actions = await context.getByRole("button").allTextContents();
  const folder = actions.findIndex((label) => label.startsWith("Open in "));
  assert(folder >= 0);
  assert.equal(actions[folder + 1], "Open guide");
}

async function assertCaptureGuidance(topic) {
  const sourceControl = button(topic, "Edit Markdown source");
  await sourceControl.waitFor();
  await topic.page().evaluate(() => document.fonts.ready);
  const title = await box(heading(topic, "Instructions"));
  const guidance = text(topic, "Start writing. We’ll save as you go.");
  const bounds = await box(guidance);
  assert(
    title.x + title.width <= bounds.x || title.y + title.height <= bounds.y,
    "The Instructions heading and save guidance do not overlap",
  );
  const source = await box(sourceControl);
  assert(
    bounds.x + bounds.width <= source.x,
    "The guidance fits before the editor controls",
  );
  assert(
    await guidance.evaluate((node) => {
      const range = document.createRange();
      range.selectNodeContents(node);
      const text = range.getBoundingClientRect();
      const bounds = node.getBoundingClientRect();
      return (
        text.width > 0 && text.left >= bounds.left && text.right <= bounds.right
      );
    }),
    "The complete save guidance fits inside its visible bounds",
  );
}

async function assertInstructionActions(scope, description, actions) {
  const bounds = await box(scope);
  const copy = await box(description);
  for (const control of actions) {
    const action = await box(control);
    assert(
      action.x >= bounds.x &&
        action.x + action.width <= bounds.x + bounds.width,
      `${control} fits horizontally in its section`,
    );
    assert(
      narrow
        ? action.y >= copy.y + copy.height
        : action.y < copy.y + copy.height && action.x >= copy.x + copy.width,
      `${control} appears ${narrow ? "below" : "beside"} its text`,
    );
  }
}

async function assertProjectTopics(scope, preview, modeButton, editButton) {
  assert.deepEqual(
    await scope
      .locator(
        ".settings-list-row-title .project-topic-title > span:first-child",
      )
      .allTextContents(),
    [
      "Tickets",
      "Updates",
      "Documents",
      "Files",
      "Evidence",
      "Plans",
      "Whiteboards",
      "Today",
    ],
    "Project topics keep their order",
  );
  const copy = await box(text(scope, preview));
  const mode = await box(button(scope, modeButton));
  const edit = await box(button(scope, editButton));
  const name = await box(text(scope, "Tickets"));
  if (copy.y < name.y + name.height) {
    // A wide list reads in one row: name, preview, mode, Edit.
    pixels(copy.x, name.x + 90, "The topic preview follows the name column");
    assert(
      copy.x + copy.width <= mode.x && mode.x + mode.width <= edit.x,
      "The preview, mode and Edit stay in that order",
    );
  } else {
    pixels(copy.x, name.x, "The topic preview starts at the title");
    pixels(
      copy.x + copy.width,
      edit.x + edit.width,
      "The topic preview spans the row",
    );
    assert(
      mode.x + mode.width <= edit.x &&
        copy.y >= Math.max(mode.y + mode.height, edit.y + edit.height),
      "The mode stays beside or below the topic name, with Edit on the right and the preview below both",
    );
  }
}

async function projectInstructions(page, capture) {
  const ticketPreview = "Link the public issue URL before starting.";
  const modeButton = "How Tickets instructions apply: Adds to Workspace";
  const editButton = "Edit instructions for tickets";
  await openNavigation(page);
  await page.getByRole("button", { name: /^Settings\b/ }).click();
  await settings(page, "Instructions");
  const byProject = named(page, "region", "By Project");
  const listHeading = heading(byProject, "By Project");
  const shortcut = button(page, "By Project");
  assert((await box(shortcut)).y < 800, "The shortcut is visible at the top");
  await capture("Project-Settings-shortcut");
  await shortcut.click();
  await listHeading.and(page.locator(":focus")).waitFor();
  await capture("Project-Settings-list");
  const billing = button(byProject, "Open instructions for Billing");
  await billing.click();
  await heading(page, "Billing").waitFor();
  await button(page, "Back to Instructions").click();
  await billing.and(page.locator(":focus")).waitFor();
  await billing.press("Enter");
  await heading(page, "Billing").waitFor();
  await page.keyboard.press("Escape");
  await billing.and(page.locator(":focus")).waitFor();
  await billing.press("Enter");

  const guide = named(page, "region", "Workflow guide");
  const change = button(guide, "Change Workflow guide");
  const topicRows = named(page, "region", "Topic instructions");
  await guide.getByText(/^Selected for this Project/).waitFor();
  await text(topicRows, ticketPreview).waitFor();
  await page.evaluate(() => document.fonts.ready);
  await assertInstructionActions(
    guide,
    guide.getByText(/^Selected for this Project/),
    [button(guide, "Open"), change],
  );
  await assertProjectTopics(topicRows, ticketPreview, modeButton, editButton);
  const panelBar = await box(
    page.locator(".settings-shell:not([hidden]) .settings-panel-bar"),
  );
  assert(
    (await box(heading(page, "Billing"))).y > panelBar.y + panelBar.height,
    "The Project title stays in view after opening from the scrolled list",
  );
  await capture("Project-Settings-editor");

  await change.click();
  const menu = page.getByRole("menu");
  const selected = named(menu, "menuitemradio", "Revised workflow");
  await selected.waitFor();
  assert.equal(await selected.getAttribute("aria-checked"), "true");
  const defaultChoice = menu.getByRole("menuitemradio", {
    name: /^Use Workspace default/,
  });
  await text(defaultChoice, "Everyday workflow").waitFor();
  await capture("Project-Guide-picker");
  await page.keyboard.press("Escape");
  await change.and(page.locator(":focus")).waitFor();
  await change.click();
  await defaultChoice.click();
  await guide.getByText(/^Uses Workspace default/).waitFor();
  await text(guide, "Everyday workflow").waitFor();
  await change.click();
  await selected.click();
  await text(guide, "Revised workflow").waitFor();

  async function trashProjectGuide() {
    await button(guide, "Open").click();
    const capture = await editor(page, "Workflow guide");
    await button(capture, "Workflow guide actions").click();
    await named(menu, "menuitem", "Move to Trash").click();
    await capture.waitFor({ state: "hidden" });
    await text(guide, "Off for this Project").waitFor();
    return button(guide, "Restore");
  }

  await (await trashProjectGuide()).waitFor();
  await capture("Project-Guide-trashed");
  await button(page, "Undo").click();
  await text(guide, "Revised workflow").waitFor();
  await (await trashProjectGuide()).click();
  await button(
    page.getByRole("status").filter({ hasText: "Restored Revised workflow" }),
    "Dismiss",
  ).click();
  await change.click();
  await selected.waitFor();
  assert.equal(await selected.getAttribute("aria-checked"), "false");
  const noGuide = menu.getByRole("menuitemradio", { name: /^No guide/ });
  assert.equal(await noGuide.getAttribute("aria-checked"), "true");
  await page.keyboard.press("Escape");

  await button(page, "Add instructions for updates").click();
  const topic = await editor(page, "Instructions");
  await assertCaptureGuidance(topic);
  await heading(topic, "Instructions for updates").waitFor();
  await named(topic, "radio", "Add to Workspace").waitFor();
  const placeholder = topic.locator(
    '[aria-placeholder^="Add instructions for Billing."]',
  );
  await placeholder.waitFor();
  assert(
    await placeholder.evaluate((node) => {
      const height = parseFloat(
        getComputedStyle(node.firstElementChild, "::before").height,
      );
      return height > 0 && height <= node.clientHeight;
    }),
    "Project topic placeholder fits inside the empty editor",
  );
  await capture("Project-Topic-editor");
  await button(topic, "Close").click();
  await topic.waitFor({ state: "hidden" });
  await button(topicRows, "Edit instructions for updates")
    .and(page.locator(":focus"))
    .waitFor();
  await text(topicRows, "No text yet").waitFor();

  if (narrow)
    await page.getByRole("button", { name: /, Settings sections/ }).click();
  await button(page, "Back to All tickets").click();
  await openNavigation(page);
  await button(page, "Projects").click();
  const projects = named(page, "list", "Projects");
  await projects.getByRole("button", { name: /^Billing/ }).click();
  const instructions = named(page, "region", "Instructions");
  const projectGuide = named(instructions, "region", "Workflow guide");
  const projectTopics = named(instructions, "region", "Topic instructions");
  await text(projectGuide, "Off for this Project").waitFor();
  await assertInstructionActions(
    projectGuide,
    text(projectGuide, "Off for this Project"),
    [button(projectGuide, "Change Workflow guide")],
  );
  await text(projectTopics, ticketPreview).waitFor();
  await assertProjectTopics(
    projectTopics,
    ticketPreview,
    modeButton,
    editButton,
  );
  const checkouts = named(page, "list", "Checkouts of Billing");
  await checkouts.getByRole("listitem").hover();
  const removeCheckout = await box(button(checkouts, "Remove checkout"));
  const projectList = await box(projects);
  assert(
    removeCheckout.x + removeCheckout.width <=
      projectList.x + projectList.width,
    "Checkout actions stay inside the Projects list",
  );
  await capture("Project-Active");
  if (narrow) {
    await instructions.evaluate((section) =>
      section.scrollIntoView({ block: "start" }),
    );
    await capture("Project-Active-instructions");
  }

  const open = button(projectTopics, editButton);
  assert.equal(await open.textContent(), "Edit");
  await button(instructions, modeButton).click();
  const replace = menu.getByRole("menuitemradio", {
    name: /^Replace Workspace/,
  });
  await replace.waitFor();
  await capture("Project-Topic-mode");
  await replace.click();
  const replacement = button(
    instructions,
    "How Tickets instructions apply: Replaces Workspace",
  );
  await replacement.waitFor();
  assert.equal(await named(page, "dialog", "Instructions").count(), 0);
  await replacement.click();
  await menu.getByRole("menuitemradio", { name: /^Add to Workspace/ }).click();
  await button(instructions, modeButton).waitFor();
  await open.press("Enter");
  const existing = await editor(page, "Instructions");
  await heading(existing, "Instructions for tickets").waitFor();
  await button(existing, "Close").click();
  await existing.waitFor({ state: "hidden" });
  await open.and(page.locator(":focus")).waitFor();
  await open.click();
  const topicToTrash = await editor(page, "Instructions");
  await button(topicToTrash, "Instructions actions").click();
  await named(menu, "menuitem", "Move to Trash").click();
  await topicToTrash.waitFor({ state: "hidden" });
  await text(
    projectTopics,
    "In Trash · Uses Workspace until restored",
  ).waitFor();
  await capture("Project-Topic-trashed");
  await button(projectTopics, "Restore instructions for tickets").click();
  await open.waitFor();
  await button(
    page
      .getByRole("status")
      .filter({ hasText: "Restored Instructions for tickets" }),
    "Dismiss",
  ).click();

  await button(instructions, "Add instructions for plans").click();
  const projectTopic = await editor(page, "Instructions");
  await heading(projectTopic, "Instructions for plans").waitFor();
  await assertCaptureGuidance(projectTopic);
  await capture("Project-Topic-editor-from-Projects");
  await button(projectTopic, "Close").click();
  await projectTopic.waitFor({ state: "hidden" });

  await named(page, "radio", "Archived").click();
  await named(page, "list", "Projects")
    .getByRole("button", { name: /^Legacy API/ })
    .click();
  await text(instructions, "Reference the v1 deprecation checklist.").waitFor();
  assert(
    await text(page, "Legacy API").evaluate(
      (title) => title.scrollWidth <= title.clientWidth,
    ),
    "The archived Project name fits beside or above its actions",
  );
  assert.equal(await button(instructions, "Change Workflow guide").count(), 0);
  await text(projectTopics, "Replaces Workspace").waitFor();
  await text(
    projectTopics,
    "7 other topics have no Project instructions.",
  ).scrollIntoViewIfNeeded();
  const openArchivedTopic = button(
    projectTopics,
    "Open instructions for tickets",
  );
  await openArchivedTopic.waitFor();
  await capture("Project-Archived");

  await button(projectGuide, "Open").click();
  const archivedGuide = named(page, "dialog", "Revised workflow");
  await archivedGuide.waitFor();
  assert.equal(
    await button(archivedGuide, "Workflow guide actions").count(),
    0,
  );
  await button(archivedGuide, "Close").click();
  await archivedGuide.waitFor({ state: "hidden" });

  await openArchivedTopic.click();
  await heading(page, "Instructions for tickets").waitFor();
  await page
    .locator(".documents-page")
    .getByText(/^Legacy API is archived/)
    .waitFor();
  assert.equal(await button(page, "Edit").count(), 0);
  await capture("Project-Archived-topic");

  if (narrow) {
    await button(page, "Back to Documents").click();
    await openNavigation(page);
    await button(page, "Documents").click();
  }
  const currentWork = named(page, "region", "Current work");
  const archived = currentWork.getByRole("button", {
    name: /^Finished work\s*1$/,
  });
  if ((await archived.getAttribute("aria-expanded")) !== "true")
    await archived.click();
  await text(
    currentWork,
    "Legacy API (archived) · Replaces Workspace",
  ).waitFor();
  const billingTopic = page
    .locator("li")
    .filter({ has: text(page, "Billing · Adds to Workspace") })
    .getByRole("button", { name: "Instructions for tickets", exact: true });
  await billingTopic.click();
  await page.getByRole("region", { name: "Needs review" }).waitFor();
  await capture("Project-Documents");
  await button(page, "Review changes").click();
  const review = named(page, "dialog", "Review changes");
  await named(review, "radiogroup", "How it applies").waitFor();
  await text(review, "Instructions for tickets · Billing").waitFor();
  await capture("Project-Conflict");
  await button(review, "Later").click();
  await review.waitFor({ state: "hidden" });

  if (narrow) await button(page, "Back to Documents").click();
  await openNavigation(page);
  await page
    .getByRole("navigation", { name: "Workspace views" })
    .getByRole("button", { name: /^Chats\b/ })
    .click();
  if (narrow) await button(page, "New Chat").click();
  await button(page, "Link a record").click();
  await page.getByRole("option", { name: /Billing/ }).click();
  await button(page, "Guide: None · Billing").click();
  const popover = named(page, "dialog", "Workflow guide");
  await text(popover, "Billing · Matched by linked Project").waitFor();
  await capture("Project-New-chat");
}

/** Header lines meet and the divider runs the full height (DESIGN.md section 5). */
async function sameLine(a, b, description) {
  const [first, second] = [await box(a), await box(b)];
  pixels(first.y, second.y, description + " tops");
  pixels(first.height, second.height, description + " heights");
}

async function openTicketFromList(page) {
  await page.locator('[data-ticket-reference="T-HL1"]').click();
  await heading(page, "T-HL1").waitFor();
}

// Where panes stack, the Back arrow names the origin and returns there.
async function stackedWayBack(page, origin) {
  assert.equal(
    await page.locator(".plan-header").count(),
    0,
    "No Plan header above a stacked ticket",
  );
  const back = button(
    page.locator("#detail .detail-header"),
    "Back to " + origin,
  );
  const rect = await box(back);
  assert(
    rect.x >= 0 && rect.x + rect.width <= width,
    "Way back fits the window",
  );
  assert.equal(
    (await back.innerText()).trim(),
    "",
    "Compact Back is icon-only",
  );
  await back.hover();
  await page
    .getByRole("tooltip")
    .filter({ hasText: "Back to " + origin })
    .waitFor();
  assert.equal(await button(page, "Return to ticket list").count(), 0);
  await back.press("Enter");
  await page.locator("#detail").waitFor({ state: "hidden" });
}

// The Plan's view switch: a segmented control while its header has room, an
// "Overview ⌄" menu once Details or Tabs take that room.
const PLAN_VIEW_MENU = /^(Overview|List|Board|Flow)$/;
const planViewSwitch = (page) => {
  const header = page.locator(".plan-header").first();
  return header
    .getByRole("radiogroup", { name: "Plan view", exact: true })
    .or(header.getByRole("button", { name: PLAN_VIEW_MENU }))
    .first();
};
async function choosePlanView(page, name) {
  await planViewSwitch(page).waitFor();
  const radio = named(page.locator(".plan-header").first(), "radio", name);
  if (await radio.count()) return radio.click();
  await page
    .locator(".plan-header")
    .first()
    .getByRole("button", { name: PLAN_VIEW_MENU })
    .click();
  await named(page, "menuitemradio", name).click();
}

async function planHeaders(page, capture) {
  await openNavigation(page);
  await page.getByRole("button", { name: /^Header lanes/ }).click();
  await choosePlanView(page, "List");
  await planViewSwitch(page).waitFor();
  await capture("H-Plan-list");

  await page.locator('[data-ticket-reference="T-HL1"]').click();
  const tabsPanel = named(page, "complementary", "Tabs");
  await tabsPanel.getByRole("tab", { name: "T-HL1", selected: true }).waitFor();
  await button(tabsPanel, "Open T-HL1 as main view").waitFor();
  await capture("H-Plan-list-ticket");
  if (!narrow) {
    const planMain = page.locator(
      ".plan-workspace > .main-object-workspace > .main-object-main",
    );
    const header = planMain.locator(".plan-header").first();
    await planViewSwitch(page).waitFor();
    await button(header, "Add tickets").waitFor();
    await button(header, "Start chat with this plan").waitFor();
    pixels((await box(header)).height, 48, "Plan header height");
    await sameLine(header, tabsPanel.locator(".tph"), "Plan and Tabs headers");
    await sameLine(planMain, tabsPanel, "Plan and Tabs panes");
    assert.equal(
      await tabsPanel.evaluate(
        (node) => getComputedStyle(node).borderLeftWidth,
      ),
      "1px",
      "Tabs panel divider",
    );
  }
  await button(tabsPanel, "Close T-HL1").click();
  await button(tabsPanel, "Open T-HL1 as main view").waitFor({
    state: "hidden",
  });
}

async function filteredList(page, capture) {
  await openNavigation(page);
  await page.getByRole("button", { name: /^All tickets/ }).click();
  const filters = page.locator('button[aria-label^="Filters"]');
  await filters.focus();
  await page.keyboard.press("Enter");
  await page.getByRole("menuitem", { name: /^Status/ }).press("ArrowRight");
  await page.getByRole("menuitemradio", { name: /^Todo/ }).click();
  await page.keyboard.press("Escape");
  const chips = page.locator('[aria-label="Active filters"]');
  await chips.waitFor();
  const header = page.locator("#list header").first();
  // The chip row sits under the header's line and draws no line of its own.
  // A narrow List keeps the Availability shortcuts in a strip under its
  // header; the chips follow whichever line is last.
  let under = (await box(header)).y + (await box(header)).height;
  const shortcuts = await box(page.locator("#list .ticket-availability"));
  if (shortcuts.y >= under) {
    pixels(shortcuts.height, 36, "Availability strip height");
    under += shortcuts.height;
  }
  pixels((await box(chips)).y, under, "Filter row under the header line");
  assert.equal(
    await chips.evaluate((node) => getComputedStyle(node).boxShadow),
    "none",
    "Filter row line",
  );
  await capture("H-Filtered");
  await openTicketFromList(page);
  await capture("H-Filtered-ticket");
  if (narrow) return stackedWayBack(page, "All tickets");
  await sameLine(
    header,
    page.locator("#detail .detail-header"),
    "List and ticket headers",
  );
}

async function flowWithTicket(page, capture) {
  await openNavigation(page);
  await page.getByRole("button", { name: /^Header lanes/ }).click();
  await choosePlanView(page, "Flow");
  const card = named(page, "button", /^T-HL1 /);
  await card.waitFor();
  await capture("H-Flow");
  // Enter on the card opens its ticket in the Plan's Tabs panel; the Plan stays on Flow.
  await card.focus();
  await page.keyboard.press("Enter");
  const tabsPanel = named(page, "complementary", "Tabs");
  await tabsPanel.getByRole("tab", { name: "T-HL1", selected: true }).waitFor();
  await button(tabsPanel, "Open T-HL1 as main view").waitFor();
  await capture("H-Flow-ticket");
  if (!narrow) {
    const planMain = page.locator(
      ".plan-workspace > .main-object-workspace > .main-object-main",
    );
    const header = planMain.locator(".plan-header").first();
    await planViewSwitch(page).waitFor();
    pixels((await box(header)).height, 48, "Plan header height");
    await sameLine(header, tabsPanel.locator(".tph"), "Plan and Tabs headers");
    await sameLine(planMain, tabsPanel, "Flow and Tabs panes");
    await button(tabsPanel, "Copy reference").waitFor();
    assert.equal(await card.getAttribute("aria-pressed"), "true");
  }
  await button(tabsPanel, "Close T-HL1").click();
  await button(tabsPanel, "Open T-HL1 as main view").waitFor({
    state: "hidden",
  });
  await planViewSwitch(page).waitFor();
  assert.equal(await card.getAttribute("aria-pressed"), "true");
}

// A Plan's Overview opens clicked tickets in its Tabs panel beside the Plan.
async function planOverviewTicket(page, capture) {
  await openNavigation(page);
  await page.getByRole("button", { name: /^Header lanes/ }).click();
  await planViewSwitch(page).waitFor();
  await capture("H-Overview");
  if (narrow) {
    await named(page, "radiogroup", "Overview section")
      .getByRole("radio", { name: /^Tickets/ })
      .click();
  }
  await page.locator('[data-overview-reference="T-HL1"]').first().click();
  const tabsPanel = named(page, "complementary", "Tabs");
  await tabsPanel.getByRole("tab", { name: "T-HL1", selected: true }).waitFor();
  await button(tabsPanel, "Open T-HL1 as main view").waitFor();
  await capture("H-Overview-ticket");
  if (!narrow) {
    const planMain = page.locator(
      ".plan-workspace > .main-object-workspace > .main-object-main",
    );
    const header = planMain.locator(".plan-header").first();
    await planViewSwitch(page).waitFor();
    pixels((await box(header)).height, 48, "Plan header height");
    await sameLine(
      header,
      tabsPanel.locator(".tph"),
      "Overview and Tabs headers",
    );
    await sameLine(planMain, tabsPanel, "Overview and Tabs panes");
  }
  await button(tabsPanel, "Close T-HL1").click();
  await button(tabsPanel, "Open T-HL1 as main view").waitFor({
    state: "hidden",
  });
}

// Linked tickets open in Chat's Tabs panel beside the Chat.
async function chatWithTicket(page, capture) {
  await openNavigation(page);
  await page.getByText("Chats", { exact: true }).click();
  if (narrow) await button(page, "New Chat").waitFor();
  await page.getByRole("button", { name: /^Discuss the first ticket/ }).click();
  const chatRegion = named(page, "region", "Discuss the first ticket");
  const draft = chatRegion.getByRole("textbox", { name: /^Message / });
  await draft.fill("Keep this draft");
  const detailsToggle = chatRegion.getByRole("button", { name: /^Details/ });
  const headerTicket = chatRegion.getByRole("button", {
    name: "Open T-HL1 First",
    exact: true,
    pressed: false,
  });
  if (narrow) {
    await detailsToggle.focus();
    await page.keyboard.press("Shift+Tab");
    await headerTicket.and(page.locator(":focus-visible")).waitFor();
    await page.keyboard.press("Enter");
  } else {
    if (
      (await detailsToggle.getAttribute("aria-pressed")) !== "true" &&
      (await detailsToggle.getAttribute("aria-expanded")) !== "true"
    ) {
      await detailsToggle.click();
    }
    const details = named(page, "complementary", "Chat details");
    await button(details, "Open T-HL1 First").click();
  }
  const tabsPanel = named(page, "complementary", "Tabs");
  await tabsPanel.getByRole("tab", { name: "T-HL1", selected: true }).waitFor();
  await button(tabsPanel, "Open T-HL1 as main view").waitFor();
  await button(tabsPanel, "Actions for T-HL1").waitFor();
  await capture("H-Chat-ticket");
  if (!narrow) {
    const chat = page.locator(".chat-layout > .chat-pane");
    await sameLine(
      chat.locator(".detail-header"),
      tabsPanel.locator(".tph"),
      "Chat and Tabs headers",
    );
    await sameLine(chat, tabsPanel, "Chat and Tabs panes");
    assert.equal(
      await tabsPanel.evaluate(
        (node) => getComputedStyle(node).borderLeftWidth,
      ),
      "1px",
      "Tabs panel divider",
    );
    assert.equal(
      await chat.evaluate((node) => getComputedStyle(node).borderRightWidth),
      "0px",
      "Chat pane draws no second divider",
    );
  }
  await button(tabsPanel, "Close T-HL1").click();
  await button(tabsPanel, "Open T-HL1 as main view").waitFor({
    state: "hidden",
  });
  await tabsPanel.waitFor({ state: "hidden" });
  await heading(chatRegion, "Discuss the first ticket").waitFor();
  assert.equal(await draft.inputValue(), "Keep this draft");
  if (narrow) {
    await headerTicket.and(page.locator(":focus")).waitFor();
    await capture("H-Chat-return");
  }
}

await mkdir(target, { recursive: true });
const outputRoot = values.output ? path.resolve(values.output) : target;
await mkdir(outputRoot, { recursive: true });
const output = await mkdtemp(
  path.join(outputRoot, `instructions-visual-${values.browser}-${width}-`),
);
log("Instructions captures: " + output);

const outDir = await mkdtemp(path.join(target, "instructions-assets-"));
let server, browser;
try {
  // Install the in-memory bridge before mounting the normal App. Build all
  // routes up front so lazy imports can't invalidate optimized dependencies
  // while a browser is loading an interaction.
  const configFile = path.join(desktop, "vite.config.ts");
  await build({
    root: desktop,
    configFile,
    logLevel: "error",
    build: { outDir, reportCompressedSize: false },
    plugins: [
      {
        name: "ticketd-instructions-visual",
        transformIndexHtml: {
          order: "pre",
          handler: (html) =>
            html
              .replace("</head>", '<link rel="icon" href="data:,"></head>')
              .replace(
                'src="/src/main.tsx"',
                'src="/visual/instructions-entry.tsx"',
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
    for (const scenario of [
      windowsCaption,
      emptyInstructions,
      currentInstructions,
      documentsAndChat,
      projectInstructions,
      planHeaders,
      filteredList,
      flowWithTicket,
      planOverviewTicket,
      chatWithTicket,
    ]) {
      const context = await browser.newContext({
        viewport: { width, height: 800 },
        colorScheme: theme,
        reducedMotion: "reduce",
        timezoneId: "UTC",
        locale: "en-US",
        serviceWorkers: "block",
      });
      const page = await context.newPage();
      const errors = [];
      const release = Promise.withResolvers();
      if (scenario === currentInstructions) {
        const editorChunk = /\/assets\/MarkdownEditor-[^/]+\.js$/;
        await page.route(
          editorChunk,
          async (route) => {
            await release.promise;
            await route.continue();
          },
          { times: 1 },
        );
      }
      page.on("console", (message) => {
        if (message.type() === "error") errors.push(message.text());
      });
      page.on("pageerror", (error) => errors.push(error.message));
      try {
        const time = new Date("2026-11-28T16:00:00Z");
        if (scenario === currentInstructions)
          await page.clock.install({ time });
        else await page.clock.setFixedTime(time);
        await context.addInitScript(
          ({ theme, empty, projects, plan, customCaption }) => {
            localStorage.setItem(
              "ticketd.preferences",
              JSON.stringify({
                theme,
                setupHidden: true,
                firstRunComplete: true,
              }),
            );
            window.instructionsFixture = {
              empty,
              projects,
              plan,
              customCaption,
            };
          },
          {
            theme,
            empty: scenario === emptyInstructions,
            customCaption: scenario === windowsCaption,
            projects: scenario === projectInstructions,
            plan: [
              planHeaders,
              filteredList,
              flowWithTicket,
              planOverviewTicket,
              chatWithTicket,
            ].includes(scenario),
          },
        );
        await page.goto(origin, { waitUntil: "load" });
        await page.getByRole("main").waitFor();
        assert.equal(
          await page.locator("html").getAttribute("data-theme"),
          theme,
        );

        const capture = async (board) => {
          await page.mouse.move(0, 0);
          await page.evaluate(() => document.fonts.ready);
          await page.screenshot({
            path: path.join(output, theme, board + ".png"),
            animations: "disabled",
          });
          log(theme, board);
          assert.deepEqual(errors, [], "Browser errors");
        };
        await scenario(page, capture, release);
        assert.deepEqual(errors, [], "Browser errors");
        assert.deepEqual(
          await page.evaluate(() => window.unknownCommands),
          [],
          "Unseeded bridge commands",
        );
      } catch (error) {
        await page
          .screenshot({
            path: path.join(output, theme, scenario.name + "-failure.png"),
            timeout: 3000,
          })
          .catch(() => {});
        throw new Error(
          theme +
            " " +
            scenario.name +
            " failed" +
            (errors.length ? ": " + errors.join("\n") : ""),
          { cause: error },
        );
      } finally {
        release.resolve();
        await context.close();
      }
    }
  }
} finally {
  await browser?.close();
  await server?.close();
  await rm(outDir, { recursive: true, force: true });
}
