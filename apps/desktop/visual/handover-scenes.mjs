/* global document */
// Every situation this check pictures, by the name of the approved design's board,
// and what a person presses first on it.
export const screens = [
  ["A1", "quiet", "recipient", 1440],
  ["A2", "picked", "", 1440],
  ["A3", "queued-effort", "", 1440],
  ["A4", "starts", "", 1440],
  ["A5", "took", "", 1440],
  ["A6", "took-answered", "", 1440],
  ["C1", "picked-idle"],
  ["C4", "picked-switch"],
  ["C7", "picked-words"],
  ["C8", "picked-signin"],
  ["C9", "picked-long"],
  ["C10", "picked-guest"],
  ["C11", "picked-task"],
  ["C12", "picked-answered"],
  ["D1", "picked-idle", "gets"],
  ["D2", "picked-out", "untick"],
  ["D3", "picked-idle", "part"],
  ["D4", "picked-idle", "add"],
  ["D5", "picked-idle", "plan"],
  ["E1", "queued-more", "now"],
  ["E2", "halting"],
  ["E4", "queued", "back"],
  ["E5", "queued-question"],
  ["E6", "queued-held"],
  ["E7", "queued-two"],
  ["F1", "runs-on"],
  ["F2", "runs-many"],
  ["F3", "runs-service"],
  ["F4", "runs-all", "now"],
  ["F5", "cant-tell"],
  ["G1", "you-stopped"],
  ["G2", "stopped-early"],
  ["G3", "at-limit"],
  ["G4", "at-limit-same"],
  ["G5", "reopened"],
  ["G6", "needs-you"],
  ["G7", "folder-moved"],
  ["G8", "task-gone"],
  ["G9", "did-not-start"],
  ["H1", "took-answered", "sent"],
];

const heights = { 1440: 900, 960: 600, 480: 800 };
export const viewport = (width = 960) => ({ width, height: heights[width] });

const composer = (page) => page.locator(".chat-composer").last();

async function gets(page) {
  await composer(page)
    .getByRole("button", { name: /^What .* gets$|left out$/ })
    .click();
  await page.locator(".takes-over-gets .handover-part").first().waitFor();
  await page.evaluate(() => document.activeElement?.blur());
}

export const acts = {
  async recipient(page) {
    await composer(page)
      .getByRole("button", { name: /Choose an Agent$/ })
      .click();
    await page
      .getByRole("menuitem", { name: /^Hand off to Agent/ })
      .click({ delay: 20 });
    await page
      .getByRole("menuitem", { name: /Codex · / })
      .first()
      .waitFor();
  },
  gets,
  async untick(page) {
    await gets(page);
    await page.getByRole("checkbox", { name: "Send: Tests" }).click();
  },
  async part(page) {
    await gets(page);
    await page
      .locator(".takes-over-gets")
      .getByRole("button", { name: /Not confirmed/ })
      .click();
  },
  async add(page) {
    await gets(page);
    await page.getByRole("button", { name: /earlier message/ }).click();
  },
  async plan(page) {
    await gets(page);
    await page.getByRole("button", { name: /^Linked records/ }).click();
    await page.getByRole("checkbox", { name: "Send: Safer checkout" }).click();
  },
  async now(page) {
    await page
      .getByRole("button", { name: /^(Take over now|Switch now|Stop them)$/ })
      .hover();
    await page.getByRole("tooltip").waitFor();
  },
  async back(page) {
    await page
      .getByRole("button", { name: "Edit in the message box", exact: true })
      .click();
    await composer(page).locator(".takes-over").waitFor();
    // Off the line's button, which slid under the pointer.
    await page.mouse.move(0, 0);
  },
  async sent(page) {
    await page.getByRole("button", { name: /sent with this/ }).click();
    await page.locator(".handover-sent").waitFor();
  },
};
