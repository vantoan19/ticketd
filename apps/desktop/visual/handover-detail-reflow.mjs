/* global document, getComputedStyle, NodeFilter */
import assert from "node:assert/strict";

const reviewer =
  "International Reconciliation and Settlement Compliance Principal Reviewer";

export const detailReflow = [
  [
    "picked-prompt",
    "picked-idle",
    "",
    480,
    { height: 600, dark: true, reviewer },
  ],
  [
    "waiting-prompt",
    "queued-two",
    "",
    480,
    { height: 600, dark: true, reviewer },
  ],
  ["accepted-prompt", "took-answered", "", 480, { height: 600, reviewer }],
  ["zoomed-prompt", "picked-idle", "", 240, { height: 300 }],
  ["zoomed-excerpt", "picked-idle", "", 240, { height: 300 }],
  ["enlarged-excerpt", "picked-idle", "", 480, { height: 600, textScale: 2 }],
  ["wide-handoff", "picked-idle", "", 960, { height: 600 }],
];

async function checkPrompt(composer, scenario, label) {
  const prompt =
    scenario === "queued-two" || scenario === "took-answered"
      ? `Reply to ${label}…`
      : `What should ${label} do?`;
  const box = composer.getByRole("textbox", { name: prompt, exact: true });
  await box.waitFor();
  assert.equal(await box.getAttribute("placeholder"), prompt);
  if (await box.inputValue()) await box.fill("");
  assert.equal(await box.inputValue(), "");
  const dimensions = await box.evaluate((node) => ({
    visible: node.clientHeight,
    total: node.scrollHeight,
    fieldBottom: node.getBoundingClientRect().bottom,
    toolbarTop: node
      .closest("form")
      .querySelector(".chat-composer-row")
      .getBoundingClientRect().top,
  }));
  assert(
    dimensions.total <= dimensions.visible + 1,
    `The complete empty prompt should fit without scrolling: ${JSON.stringify(dimensions)}`,
  );
  assert(
    dimensions.fieldBottom <= dimensions.toolbarTop + 1,
    "The toolbar clears the prompt",
  );
}

async function checkExcerpt(page, composer, width, capture) {
  const disclosure = composer.getByRole("button", {
    name: "What Reviewer gets",
    exact: true,
  });
  await disclosure.click();
  const preview = page.getByRole("dialog", {
    name: "What Reviewer gets",
    exact: true,
  });
  const warning = preview.getByRole("button", { name: /^Not confirmed/ });
  await warning.waitFor();
  const splitWords = await warning.evaluate((element) => {
    const words = [];
    for (const selector of [
      ".handover-excerpt-label",
      ".handover-excerpt-source",
    ]) {
      const walker = document.createTreeWalker(
        element.querySelector(selector),
        NodeFilter.SHOW_TEXT,
      );
      while (walker.nextNode()) {
        const wordNode = walker.currentNode;
        for (const match of wordNode.textContent.matchAll(/\S+/g)) {
          const range = document.createRange();
          range.setStart(wordNode, match.index);
          range.setEnd(wordNode, match.index + match[0].length);
          if (range.getClientRects().length > 1) words.push(match[0]);
        }
      }
    }
    return words;
  });
  assert.deepEqual(
    splitWords,
    [],
    `Warning and source keep whole words at ${width}px`,
  );
  const scrollBefore = await warning.evaluate((element, atBottom) => {
    element.focus({ preventScroll: true });
    const panel = element.closest(".takes-over-gets");
    // Activate near the visible bottom edge, as with a short panel or large text.
    if (atBottom) {
      panel.scrollTop +=
        element.getBoundingClientRect().bottom -
        panel.getBoundingClientRect().bottom +
        1;
    }
    return panel.scrollTop;
  }, width < 960);
  await page.keyboard.press("Enter");
  assert.equal(await warning.getAttribute("aria-expanded"), "true");
  const excerpt = preview.getByRole("textbox", {
    name: "Not confirmed",
    exact: true,
  });
  await excerpt.waitFor();
  const firstLine = await excerpt.evaluate((element) => {
    const panel = element.closest(".takes-over-gets").getBoundingClientRect();
    const { top } = element.getBoundingClientRect();
    const style = getComputedStyle(element);
    const bottom =
      top +
      parseFloat(style.borderTopWidth) +
      parseFloat(style.paddingTop) +
      parseFloat(style.lineHeight);
    return { top, bottom, panelTop: panel.top, panelBottom: panel.bottom };
  });
  assert(
    firstLine.top >= firstLine.panelTop - 1 &&
      firstLine.bottom <= firstLine.panelBottom + 1,
    `The beginning of the expanded excerpt is readable: ${JSON.stringify(firstLine)}`,
  );
  if (width === 960) {
    assert.equal(
      await warning.evaluate(
        (element) => element.closest(".takes-over-gets").scrollTop,
      ),
      scrollBefore,
      "An excerpt that is already readable does not move the scroll position",
    );
  }
  await capture("-expanded");
  await page.keyboard.press("Tab");
  assert(
    await excerpt.evaluate((element) => element === document.activeElement),
    "Tab moves to the expanded excerpt",
  );
  await page.keyboard.press("Escape");
  await preview.waitFor({ state: "hidden" });
  assert(
    await disclosure.evaluate((element) => element === document.activeElement),
    "Escape restores disclosure focus",
  );
}

export async function checkDetailReflow(
  page,
  id,
  scene,
  width,
  label,
  capture,
) {
  const composer = page.locator(".chat-composer");
  if (id.endsWith("prompt") || id === "wide-handoff")
    await checkPrompt(composer, scene, label ?? "Reviewer");
  if (id.endsWith("excerpt") || id === "wide-handoff")
    await checkExcerpt(page, composer, width, capture);
}
