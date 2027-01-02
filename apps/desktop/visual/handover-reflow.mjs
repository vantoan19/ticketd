/* global document, getComputedStyle, innerWidth, innerHeight */
import assert from "node:assert/strict";

const multiword =
  "International Reconciliation and Settlement Compliance Principal Reviewer";
const unbroken = "ReconciliationSettlementCompliancePrincipalReviewer";
export const reflow = [
  [
    "home-enlarged",
    "picked-home",
    "",
    480,
    { height: 600, reviewer: multiword, dark: true, textScale: 2 },
  ],
  [
    "home-enlarged-light",
    "picked-home",
    "",
    480,
    { height: 600, reviewer: multiword, textScale: 2 },
  ],
  [
    "preview-narrow",
    "picked-idle",
    "",
    390,
    { height: 844, reviewer: multiword },
  ],
  [
    "preview-minimum",
    "picked-idle",
    "",
    480,
    { height: 600, reviewer: unbroken, dark: true },
  ],
  [
    "preview-split",
    "picked-idle",
    "",
    1024,
    { height: 768, reviewer: multiword },
  ],
  [
    "preview-enlarged",
    "picked-idle",
    "",
    480,
    { height: 600, reviewer: multiword, dark: true, textScale: 2 },
  ],
  [
    "waiting-narrow",
    "queued-two",
    "",
    390,
    { height: 844, reviewer: unbroken, fileOnly: true },
  ],
  [
    "blocked-enlarged",
    "no-answer",
    "",
    480,
    {
      height: 600,
      reviewer: multiword + " for Regional Operations",
      dark: true,
      textScale: 2,
      fileOnly: true,
    },
  ],
];

async function assertFits(locator, within, label) {
  const box = await within.boundingBox();
  assert(box, `${label} container is visible`);
  const outside = await locator.evaluate((element, box) => {
    const range = document.createRange();
    range.selectNodeContents(element);
    const frames = [element.getBoundingClientRect(), ...range.getClientRects()];
    return frames.some(
      ({ left, right }) => left < box.x - 1 || right > box.x + box.width + 1,
    );
  }, box);
  assert(!outside, `${label} fits horizontally`);
}

async function assertFocusOutlineFits(button, label) {
  const fits = await button.evaluate((element) => {
    const outline = getComputedStyle(element);
    const reach = Math.max(
      0,
      parseFloat(outline.outlineWidth) + parseFloat(outline.outlineOffset),
    );
    const control = element.getBoundingClientRect();
    const scrollArea = element.closest(".takes-over").getBoundingClientRect();
    return (
      element.matches(":focus-visible") &&
      outline.outlineStyle !== "none" &&
      control.top - reach >= scrollArea.top - 1 &&
      control.bottom + reach <= scrollArea.bottom + 1 &&
      control.left - reach >= scrollArea.left - 1 &&
      control.right + reach <= scrollArea.right + 1
    );
  });
  assert(fits, `${label} focus outline fits inside the scrolling notice`);
}

export async function checkNoticeActionEdge(page) {
  const action = page.locator(".takes-over .ui-button-secondary");
  const fits = await action.evaluate((element) => {
    const control = element.getBoundingClientRect();
    const notice = element.closest(".takes-over");
    const bounds = notice.getBoundingClientRect();
    const top = bounds.top + notice.clientTop;
    const left = bounds.left + notice.clientLeft;
    return (
      control.top - top >= 1 &&
      control.left - left >= 1 &&
      top + notice.clientHeight - control.bottom >= 1 &&
      left + notice.clientWidth - control.right >= 1
    );
  });
  assert(fits, "The secondary action's outer edge fits inside the notice");
}

export async function scaleReflowText(page, textScale) {
  if (!textScale) return;
  await page.evaluate((scale) => {
    // Enlarge text and its line heights without enlarging controls or the window.
    const root = document.documentElement;
    const style = getComputedStyle(root);
    const tokens = [...style]
      .filter((key) => key.startsWith("--text-"))
      .map((key) => [key, style.getPropertyValue(key).trim()]);
    for (const [key, value] of tokens) {
      if (/^\d+(\.\d+)?px$/.test(value))
        root.style.setProperty(key, `${parseFloat(value) * scale}px`);
    }
  }, textScale);
}

export async function checkReflow(
  page,
  { scene, reviewer, textScale },
  capture,
) {
  await scaleReflowText(page, textScale);
  const composer = page.locator(".chat-composer");
  if (scene === "picked-home") {
    const note = composer.getByText(/^This stays Builder's Home Chat/);
    const queue = composer.getByRole("button", { name: "Queue", exact: true });
    const failures = [];
    if (
      !(await note.evaluate((element) => {
        const { lineHeight, fontSize } = getComputedStyle(element);
        return parseFloat(lineHeight) >= parseFloat(fontSize);
      }))
    )
      failures.push("The guidance leaves room for each line of enlarged text");
    if (
      !(await queue.evaluate((element) => {
        const { left, right, top, bottom } = element.getBoundingClientRect();
        const hit = document.elementFromPoint(
          (left + right) / 2,
          (top + bottom) / 2,
        );
        return bottom <= innerHeight && element.contains(hit);
      }))
    )
      failures.push("Queue is visible and reachable before scrolling");
    assert.deepEqual(failures, []);
    await capture("-initial");

    const guidance = composer.locator(".takes-over");
    const header = page.locator("[data-chat-header]:visible");
    const headerTop = await header.evaluate(
      (element) => element.getBoundingClientRect().top,
    );
    const bounds = await guidance.boundingBox();
    assert(bounds);
    await page.mouse.move(
      bounds.x + bounds.width / 2,
      bounds.y + bounds.height / 2,
    );
    await page.mouse.wheel(0, 240);
    await page.waitForFunction(
      () => document.querySelector(".takes-over")?.scrollTop > 0,
    );
    assert.equal(
      await header.evaluate((element) => element.getBoundingClientRect().top),
      headerTop,
      "Scrolling the guidance leaves the Chat header in place",
    );

    const field = composer.locator("textarea");
    const toolbar = composer.locator(".chat-composer-row");
    await field.press("Tab");
    const toolbarHasFocus = () =>
      toolbar.evaluate((element) => element.contains(document.activeElement));
    if (!(await toolbarHasFocus())) {
      // On macOS, WebKit may require Option+Tab to focus buttons.
      await field.press("Alt+Tab");
    }
    assert(await toolbarHasFocus(), "Tab reaches the toolbar from the message");
    await queue.focus();
    assert(
      await queue.evaluate((element) => element === document.activeElement),
      "Queue can take keyboard focus",
    );
    await queue.click({ trial: true });

    const original = await field.inputValue();
    await field.focus();
    await field.evaluate((element) => {
      element.setSelectionRange(element.value.length, element.value.length);
    });
    await page.keyboard.insertText(" #");
    const option = page.getByRole("option", { name: /Test payment retries/ });
    await option.waitFor();
    assert(
      await option.evaluate((element) => {
        const { top, bottom } = element.getBoundingClientRect();
        const tray = element.closest(".chat-tray").getBoundingClientRect();
        return top >= 0 && bottom <= tray.top;
      }),
      "The record suggestion remains visible above the tray",
    );
    await option.click({ trial: true });
    await page.keyboard.press("Escape");
    await option.waitFor({ state: "hidden" });
    await field.fill(original);
    return;
  }
  if (scene === "picked-idle") {
    const row = composer.locator(".takes-over");
    const title = `What ${reviewer} gets`;
    const trigger = row.getByRole("button", { name: title, exact: true });
    const cancel = row.getByRole("button", {
      name: "Stay with Builder",
      exact: true,
    });
    await assertFits(trigger, composer, "Preview button and full label");
    await assertFits(cancel, composer, "Cancel button");
    await trigger.focus();
    await page.keyboard.press("Enter");
    const preview = page.getByRole("dialog", { name: title, exact: true });
    await preview
      .getByRole("heading", { name: "Sent with your message" })
      .waitFor();
    await capture("-disclosure");
    await page.keyboard.press("Escape");
    await preview.waitFor({ state: "hidden" });
    assert(
      await trigger.evaluate((element) => element === document.activeElement),
      "Escape returns focus to the preview button",
    );
    await assertFocusOutlineFits(trigger, "Preview button");
    await trigger.click();
    await preview.waitFor();
    await page.keyboard.press("Escape");
    await preview.waitFor({ state: "hidden" });
    await cancel.focus();
    await assertFocusOutlineFits(cancel, "Cancel button");
    await trigger.focus();
    await cancel.click({ trial: true });
    return;
  }

  const queue = composer.getByRole("region", {
    name: `Handoff to ${reviewer}`,
  });
  const status = queue.getByRole("status");
  const action = queue.getByRole("button", {
    name: scene === "no-answer" ? "Check again" : "Take over now",
    exact: true,
  });
  await assertFits(status, status, "Waiting status text");
  await assertFits(action, composer, "Waiting action");
  const [statusBounds, actionBounds, messageBounds] = await Promise.all([
    status.boundingBox(),
    action.boundingBox(),
    queue.locator(".chat-queue-card").first().boundingBox(),
  ]);
  assert(statusBounds && actionBounds && messageBounds);
  assert(
    Math.max(
      statusBounds.y + statusBounds.height,
      actionBounds.y + actionBounds.height,
    ) <=
      messageBounds.y + 1,
    "The waiting status and action stay above the queued message",
  );
  await action.click({ trial: true });
  const cancel = queue.getByRole("button", {
    name:
      scene === "no-answer"
        ? "Stop waiting. It may have arrived"
        : "Remove. Builder stays",
    exact: true,
  });
  await cancel.focus();
  await cancel.click({ trial: true });
  for (const button of await composer
    .locator(".chat-composer-row button:visible")
    .all()) {
    await button.scrollIntoViewIfNeeded();
    const fullyVisible = await button.evaluate((element) => {
      const { left, right, top, bottom } = element.getBoundingClientRect();
      return (
        left >= 0 && right <= innerWidth && top >= 0 && bottom <= innerHeight
      );
    });
    assert(fullyVisible, "Each toolbar button scrolls fully into view");
    if (await button.isEnabled()) {
      await button.focus();
      assert(
        await button.evaluate((element) => element === document.activeElement),
        "Toolbar button can be focused",
      );
      await button.click({ trial: true });
    }
  }
}
