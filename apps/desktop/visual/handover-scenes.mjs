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
  ["B1", "quiet", "models"],
  ["B2", "quiet", "menu"],
  ["B3", "quiet-limit"],
  ["B4", "quiet-restart"],
  ["B5", "quiet-error"],
  ["B6", "quiet-plain", "models"],
  ["B7", "quiet-task", "switches"],
  ["C1", "picked-idle"],
  ["C2", "picked-other"],
  ["C3", "picked-cross"],
  ["C4", "picked-switch"],
  ["C5", "picked-restart"],
  ["C6", "picked-plain"],
  ["C7", "picked-words"],
  ["C8", "picked-signin"],
  ["C9", "picked-long"],
  ["C10", "picked-guest"],
  ["C11", "picked-task"],
  ["C12", "picked-answered"],
  ["C13", "picked-back"],
  ["D1", "picked-idle", "gets"],
  ["D2", "picked-out", "untick"],
  ["D3", "picked-idle", "part"],
  ["D4", "picked-idle", "add"],
  ["D5", "picked-idle", "plan"],
  ["E1", "queued-more", "now"],
  ["E2", "halting"],
  ["E3", "queued-switch"],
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
  ["G10", "no-answer"],
  ["G11", "aside"],
  ["H1", "took-answered", "sent"],
  ["H2", "took-held", "held"],
  ["H3", "took-reply"],
  ["H4", "took-switch"],
  ["H5", "took-plain"],
  ["H6", "took-back"],
  ["I1", "queued", "", 960, { open: "Checkout review" }],
  ["I2", "needs-you", "", 960, { open: "Checkout review" }],
  ["I3", "no-answer", "", 960, { open: "Checkout review" }],
  ["I4", "took-answered", "", 960, { open: "Checkout review" }],
  ["J1", "picked", "", 960, { dark: true }],
  ["J1-2", "queued", "", 960, { dark: true }],
  ["J1-3", "needs-you", "", 960, { dark: true }],
  ["J1-4", "took-answered", "", 960, { dark: true }],
  ["J2", "picked", "", 480],
  ["J2-2", "queued", "", 480],
  ["J2-3", "needs-you", "", 480],
  ["J2-4", "picked-idle", "gets", 480],
  ["J2-5", "took-answered", "", 480],
];

const heights = { 1440: 900, 960: 600, 480: 800 };
export const viewport = (width = 960) => ({ width, height: heights[width] });

export function waitForChatTranscript(page, open) {
  // New Chat has a composer before the selected Chat finishes opening.
  const message =
    open === "Checkout review"
      ? "The waiting screen keeps the order visible."
      : /^Make the payment retry safe\./;
  return page
    .getByLabel("Conversation", { exact: true })
    .getByText(message, { exact: true })
    .waitFor();
}

const composer = (page) => page.locator(".chat-composer").last();

async function gets(page) {
  await composer(page)
    .getByRole("button", { name: /^What .* gets$|left out$/ })
    .click();
  await page.locator(".takes-over-gets .handover-part").first().waitFor();
  await page.evaluate(() => document.activeElement?.blur());
}

// Another Harness's models, from the picker in the message box.
async function models(page) {
  await composer(page)
    .getByRole("button", { name: /, model / })
    .click();
  await page.getByRole("tab", { name: "Claude Code" }).click();
  await page.getByRole("radio", { name: /^Opus 5\.5/ }).waitFor();
  await page.mouse.move(0, 0);
}

async function chatMenu(page, item, row) {
  await page.getByRole("button", { name: "Chat actions" }).click();
  await page.getByRole("menuitem", { name: item }).click({ delay: 20 });
  await page.getByRole("menuitem", { name: row }).first().waitFor();
}

export const acts = {
  models,
  menu: (page) => chatMenu(page, /^Hand off to Agent/, /Codex · /),
  switches: (page) => chatMenu(page, /^Switch Harness/, /^Claude Code/),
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
    await page.mouse.move(0, 0);
  },
  async add(page) {
    await gets(page);
    await page.getByRole("button", { name: /earlier message/ }).click();
    await page.mouse.move(0, 0);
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
  async held(page) {
    await page.getByRole("button", { name: /on hold$/ }).click();
    await page.mouse.move(0, 0);
  },
  async sent(page) {
    await page.getByRole("button", { name: /sent with this/ }).click();
    await page.locator(".handover-sent").waitFor();
  },
};
