/* global document, localStorage */
import assert from "node:assert/strict";
import path from "node:path";

async function chat(browser, origin, width, height, theme) {
  const context = await browser.newContext({
    viewport: { width: 960, height },
    reducedMotion: "reduce",
  });
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  await page.clock.setFixedTime(new Date("2026-12-01T10:46:00Z"));
  await page.addInitScript((appearance) => {
    localStorage.setItem(
      "ticketd.preferences",
      JSON.stringify({
        theme: appearance,
        setupHidden: true,
        firstRunComplete: true,
      }),
    );
  }, theme);
  await page.goto(`${origin}/?scene=quiet`);
  await page
    .getByRole("button", { name: /^Chats/ })
    .first()
    .click();
  await page
    .getByRole("button", { name: /^Payment retries/ })
    .first()
    .click();
  await page.locator(".chat-composer").waitFor();
  await page.setViewportSize({ width, height });
  if (width < 560) {
    await page
      .getByRole("list", { name: "Chats" })
      .waitFor({ state: "hidden" });
  }
  await page.evaluate(() => document.fonts.ready);
  return page;
}

async function focused(page, locator) {
  try {
    await locator.and(page.locator(":focus")).waitFor();
  } catch (cause) {
    const actual = await page.evaluate(() =>
      document.activeElement?.outerHTML.slice(0, 300),
    );
    throw new Error(`Expected focus on ${locator}; actual focus: ${actual}`, {
      cause,
    });
  }
}

async function checkLayout(page, option, width, parent, stacked) {
  const menu = option.locator("xpath=ancestor::*[@role='menu'][1]");
  await option.waitFor();
  const bounds = await menu.boundingBox();
  assert(
    bounds && bounds.x >= 0 && bounds.x + bounds.width <= width + 1,
    `Destination menu fits the ${width}px window: ${JSON.stringify(bounds)}`,
  );
  for (const row of await menu.getByRole("menuitem").all()) {
    const label = row.locator(".agent-recipient-text > span");
    if (await label.count()) {
      const clipped = await label.evaluate(
        (node) => node.scrollWidth > node.clientWidth + 1,
      );
      assert(
        !clipped,
        `Destination name is clipped at ${width}px: ${await label.innerText()} (menu width ${bounds.width}px)`,
      );
    }
  }
  if (!stacked) {
    const main = await parent.boundingBox();
    assert(
      main &&
        (bounds.x + bounds.width <= main.x + 10 ||
          bounds.x >= main.x + main.width - 10),
      "The destination menu opens beside its parent in a wide window",
    );
    assert.equal(
      await menu.getByRole("menuitem", { name: /^Back to / }).count(),
      0,
    );
  }
}

/** Layout and interactions through the same running Chat as the handover captures. */
export async function verifyNarrowMenu(browser, origin, output) {
  for (const [width, height, theme] of [
    [240, 300, "dark"],
    [390, 844, "light"],
    [480, 600, "dark"],
    [560, 600, "light"],
    [640, 600, "dark"],
    [880, 600, "dark"],
    [960, 600, "light"],
  ]) {
    const page = await chat(browser, origin, width, height, theme);
    try {
      for (const source of width === 240
        ? ["header"]
        : ["composer", "header"]) {
        const stacked =
          width < 560 || (source === "composer" && [560, 880].includes(width));
        const trigger = page.getByRole("button", {
          name: source === "composer" ? /Choose an Agent$/ : "Chat actions",
        });
        const branch = page.getByRole("menuitem", {
          name: "Hand off to Agent",
          exact: true,
        });
        const back = page.getByRole("menuitem", {
          name: "Back to Hand off to Agent",
        });
        const reviewer = page.getByRole("menuitem", { name: /^Reviewer\b/ });
        await trigger.click();
        const parent = branch.locator("xpath=ancestor::*[@role='menu'][1]");
        await branch.click();
        await checkLayout(page, reviewer, width, parent, stacked);
        await page
          .getByRole("menuitem", { name: /^Security Expert\b/ })
          .waitFor();
        await page.getByRole("menuitem", { name: /^Writer\b/ }).waitFor();
        await page.screenshot({
          path: path.join(
            output,
            `${width}x${height}-${theme}-${source}-handoff-menu.png`,
          ),
          animations: "disabled",
        });
        if (stacked) {
          await focused(page, back);
          await back.click();
          await focused(page, branch);
          await page.keyboard.press("ArrowRight");
          await focused(page, back);
          await page.keyboard.press("ArrowLeft");
          await focused(page, branch);
          await page.keyboard.press("Enter");
          await focused(page, back);
        }
        await page.keyboard.press("Escape");
        await focused(page, branch);
        await page.keyboard.press("Escape");
        await focused(page, trigger);

        await page.keyboard.press("Enter");
        await page.keyboard.press("h");
        await focused(page, branch);
        await page.keyboard.press("ArrowRight");
        if (stacked) await focused(page, back);
        if (source === "composer") {
          await page.keyboard.press(stacked ? "ArrowDown" : "Home");
          await focused(page, reviewer);
          await page.keyboard.press("Enter");
        } else {
          await reviewer.click();
        }
        await page
          .getByRole("status")
          .filter({ hasText: /^Reviewer takes over/ })
          .waitFor();
        await page.getByRole("button", { name: "Stay with Builder" }).click();
        if (source === "header" && width < 560) {
          await trigger.click();
          await page
            .getByRole("menuitem", { name: "Switch Harness", exact: true })
            .click();
          const claude = page.getByRole("menuitem", { name: /^Claude Code\b/ });
          await checkLayout(page, claude, width, parent, stacked);
          await claude.click();
          await page
            .getByRole("status")
            .filter({ hasText: /switches to Claude Code/i })
            .waitFor();
          await page.getByRole("button", { name: "Stay with Codex" }).click();
        }
      }
      if (width === 480) {
        await page.getByRole("button", { name: /Choose an Agent$/ }).click();
        await page.getByRole("menuitemradio", { name: /^Reviewer\b/ }).click();
        await page
          .getByRole("button", { name: /^Sending to Reviewer\./ })
          .waitFor();
        assert.equal(
          await page
            .getByRole("status")
            .filter({ hasText: /^Reviewer takes over/ })
            .count(),
          0,
        );
      }
    } finally {
      await page.context().close();
    }
  }
}
