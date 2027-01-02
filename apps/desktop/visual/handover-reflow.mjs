/* global document, getComputedStyle, innerWidth, innerHeight */
import assert from "node:assert/strict";

const multiword =
  "International Reconciliation and Settlement Compliance Principal Reviewer";
const unbroken = "ReconciliationSettlementCompliancePrincipalReviewer";
export const reflow = [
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
    await trigger.click();
    await preview.waitFor();
    await page.keyboard.press("Escape");
    await preview.waitFor({ state: "hidden" });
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
