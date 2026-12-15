import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import path from "node:path";
import { remote } from "webdriverio";

const cli = path.resolve(
  process.env.TICKETD_SMOKE_CLI ?? "target/debug/ticketd",
);
const runCli = (...args) =>
  JSON.parse(execFileSync(cli, args, { encoding: "utf8" }));
const browser = await remote({
  hostname: "127.0.0.1",
  port: 4444,
  logLevel: "error",
  capabilities: {
    "tauri:options": {
      application: path.resolve(
        process.env.TICKETD_SMOKE_DESKTOP ?? "target/debug/ticketd-desktop",
      ),
    },
  },
});

const detail = () =>
  browser.$(
    'section[aria-labelledby="detail-heading"] .detail-content:not([hidden])',
  );
try {
  // The empty workspace opens on the first-run guide.
  const empty = await browser.$("#first-run-title");
  await empty.waitForDisplayed({ timeout: 15000 });
  const started = Date.now();
  const ticket = runCli("create", "Created by CLI");
  const row = await browser.$("button*=Created by CLI");
  await row.waitForDisplayed({ timeout: 10000, interval: 100 });
  console.log(`CLI creation appeared after ${Date.now() - started} ms`);
  await row.click();
  await (await detail()).waitForDisplayed({ timeout: 10000 });
  const title = await (await detail()).$('textarea[aria-label="Title"]');
  await title.waitForDisplayed();
  runCli("change", ticket.reference, "--title", "Changed by CLI");
  const changed = Date.now();
  await browser.waitUntil(
    async () => (await title.getValue()) === "Changed by CLI",
    {
      timeout: 10000,
      interval: 100,
      timeoutMsg: "Clean editor did not refresh after CLI change",
    },
  );
  console.log(`CLI update appeared after ${Date.now() - changed} ms`);
  const footer = await browser.$('nav[aria-label="Workspace controls"]');
  const syncStatus = await footer.$(
    'button[aria-label="Sync status: Not syncing yet"]',
  );
  await syncStatus.waitForDisplayed({ timeout: 10000 });
  await syncStatus.click();
  const popup = await browser.$('[role="dialog"][data-variant="status"]');
  await popup.waitForDisplayed();
  await browser.waitUntil(
    () =>
      browser.execute(
        (trigger, panel) => {
          const box = panel.getBoundingClientRect();
          const anchor = trigger.getBoundingClientRect();
          return window.innerWidth >= 768
            ? Math.abs(box.left - anchor.right - 8) <= 1
            : box.left >= 0 && box.right <= window.innerWidth;
        },
        syncStatus,
        popup,
      ),
    { timeoutMsg: "Sync status popup did not anchor to the footer control" },
  );
  await browser.keys(["ArrowDown"]);
  const drive = await popup.$('button[aria-label="Google Drive"]');
  await browser.waitUntil(() =>
    browser.execute((button) => document.activeElement === button, drive),
  );
  const card = await popup.$('section[aria-label="Google Drive details"]');
  await card.waitForDisplayed();
  await browser.keys(["ArrowRight"]);
  await browser.waitUntil(() =>
    browser.execute(
      (section) => section.contains(document.activeElement),
      card,
    ),
  );
  await browser.keys(["Escape"]);
  await card.waitForExist({ reverse: true });
  assert(
    await browser.execute((button) => document.activeElement === button, drive),
    "Escape did not return focus to the Workspace sync row",
  );
  await browser.keys(["Escape"]);
  await popup.waitForDisplayed({ reverse: true });
  console.log(
    "Sync status: empty Workspace, keyboard detail, Escape focus return",
  );

  const project = runCli(
    "project",
    "create",
    "Benchmark project",
    process.cwd(),
  );
  let tickets;
  for (let batch = 0; batch < 10; batch++) {
    const operations = Array.from({ length: 100 }, (_, i) => ({
      operation: "create",
      name: `ticket${i}`,
      title: `Benchmark ticket ${batch * 100 + i}`,
      project_id: project.id,
    }));
    tickets = JSON.parse(
      execFileSync(cli, ["batch", "-"], {
        input: JSON.stringify(operations),
        encoding: "utf8",
      }),
    );
  }
  const root = tickets.at(-1);
  execFileSync(cli, ["batch", "-"], {
    input: JSON.stringify([
      {
        operation: "change",
        ticket: root.reference,
        change: {
          add_blockers: tickets.slice(0, 49).map((item) => item.reference),
        },
      },
    ]),
  });
  // The desktop picks up CLI writes by itself; no refresh is requested.
  const projectButton = await (
    await browser.$('nav[aria-label="Project scopes"]')
  ).$("button=Benchmark project");
  await projectButton.waitForDisplayed({ timeout: 10000 });
  await browser.waitUntil(
    async () =>
      (await projectButton.isStable()) && (await projectButton.isClickable()),
    { timeout: 10000, timeoutMsg: "Benchmark project button did not settle" },
  );
  let clock = Date.now();
  await projectButton.click();
  await browser.waitUntil(
    async () => (await projectButton.getAttribute("aria-current")) === "page",
  );
  const benchmarkRow = await browser.$(
    `button[data-ticket-reference="${root.reference}"]`,
  );
  await benchmarkRow.waitForDisplayed({ timeout: 10000 });
  console.log(`Project selection: ${Date.now() - clock} ms`);
  // Rows can be visible while the list is still moving into place. Wait for
  // the pointer hit target to settle before measuring how long the editor takes.
  await browser.waitUntil(
    async () =>
      (await benchmarkRow.isStable()) && (await benchmarkRow.isClickable()),
    { timeout: 10000, timeoutMsg: "Benchmark ticket row did not settle" },
  );
  clock = Date.now();
  await benchmarkRow.click();
  await browser.waitUntil(
    () =>
      browser.execute(
        () =>
          document.querySelector(
            'section[aria-labelledby="detail-heading"] .detail-content:not([hidden]) textarea[aria-label="Title"]',
          )?.value === "Benchmark ticket 999",
      ),
    { timeout: 10000, timeoutMsg: "Benchmark ticket 999 did not open" },
  );
  console.log(`Editor opening: ${Date.now() - clock} ms`);
  await (
    await browser.$(
      'section[aria-labelledby="detail-heading"] button[aria-label="Ticket actions"]',
    )
  ).click();
  await (
    await browser.$(
      '//*[@role="menuitem" and normalize-space(.)="Open in graph"]',
    )
  ).click();
  const graphView = await browser.$('section[aria-label="Graph"]');
  await browser.waitUntil(
    async () => (await graphView.$$(".react-flow__node")).length === 50,
    { timeout: 15000 },
  );
  console.log(`50-node graph loading and layout: ${Date.now() - clock} ms`);
  const pane = await graphView.$(".react-flow__pane");
  const viewport = await graphView.$(".react-flow__viewport");
  const beforePan = await viewport.getCSSProperty("transform");
  clock = Date.now();
  await pane.scrollIntoView({ block: "center", inline: "center" });
  const gesture = await browser.execute((element) => {
    const box = element.getBoundingClientRect();
    const left = Math.max(0, box.left);
    const top = Math.max(0, box.top);
    const right = Math.min(window.innerWidth, box.right);
    const bottom = Math.min(window.innerHeight, box.bottom);
    const events = [];
    window.__graphPanEvents = events;
    for (const type of [
      "pointerdown",
      "pointermove",
      "pointerup",
      "mousedown",
      "mousemove",
      "mouseup",
    ]) {
      document.addEventListener(
        type,
        (event) => {
          events.push({
            type,
            x: event.clientX,
            y: event.clientY,
            target: event.target?.className?.toString(),
          });
        },
        { capture: true, once: type.endsWith("down") || type.endsWith("up") },
      );
    }
    // Leave room for the entire drag and verify the actual hit target, including
    // overlays and clipping, rather than assuming the pane's corner is clear.
    for (let y = Math.ceil(top + 10); y < bottom - 40; y += 10) {
      for (let x = Math.ceil(left + 10); x < right - 80; x += 10) {
        if (document.elementFromPoint(x, y) === element) {
          return { x, y, box: { left, top, right, bottom } };
        }
      }
    }
    throw new Error(
      `No unobstructed graph background: ${JSON.stringify({ left, top, right, bottom })}`,
    );
  }, pane);
  await browser
    .action("pointer")
    .move({ origin: "viewport", x: gesture.x, y: gesture.y })
    .down()
    .move({ duration: 300, x: 70, y: 30, origin: "pointer" })
    .up()
    .perform();
  const afterPan = (await viewport.getCSSProperty("transform")).value;
  if (afterPan === beforePan.value) {
    const events = await browser.execute(() => window.__graphPanEvents);
    console.error(
      "Graph pan diagnostics:",
      JSON.stringify({
        gesture,
        events,
        before: beforePan.value,
        after: afterPan,
      }),
    );
  }
  assert.notEqual(afterPan, beforePan.value);
  console.log(
    `Graph pan gesture: ${Date.now() - clock} ms (includes 300 ms gesture)`,
  );
} catch (error) {
  try {
    writeFileSync("native-failure.html", await browser.getPageSource());
    await browser.saveScreenshot("native-failure.png");
  } catch (diagnosticError) {
    console.error(
      "Could not capture native failure diagnostics",
      diagnosticError,
    );
  }
  throw error;
} finally {
  await browser.deleteSession();
}
