/* global document, localStorage, window */
import assert from "node:assert/strict";
import { log } from "node:console";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import { chromium, webkit } from "playwright";
import { build, preview } from "vite";

// Queue-first steering (Plan "Support steering for all harnesses"): the real
// desktop frontend in Playwright with a synthetic Workspace and a mocked
// bridge. Each scenario drives real keys and clicks, then asserts which bridge
// call the mock received (queue, steer, or send now), not only what shows. It
// does not run a harness; the `live_steer` ChatHost runs cover that.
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

const named = (scope, role, name) =>
  scope.getByRole(role, { name, exact: true });
const button = (scope, name) => named(scope, "button", name);
const text = (scope, name) => scope.getByText(name, { exact: true });

const harnesses = {
  claude: {
    name: "Claude Code",
    caption: "Claude Code is switching to this",
    effect: "May interrupt tools Claude Code is running",
  },
  codex: {
    name: "Codex",
    caption: "Codex reads this after its current step",
    effect: "Codex reads it after its current step",
  },
  antigravity: {
    name: "Antigravity",
    caption: "Antigravity reads this after its current step",
    effect: "Antigravity reads it after its current step",
  },
};

async function openChat(page, title) {
  await page.getByText("Chats", { exact: true }).click();
  await page.getByRole("button", { name: new RegExp("^" + title) }).click();
}

const composer = (page, placeholder) => named(page, "textbox", placeholder);

async function calls(page) {
  return page.evaluate(() => window.steering.calls);
}

async function expectCalls(page, expected, description) {
  assert.deepEqual(
    (await calls(page)).map(({ method, text }) => [method, text]),
    expected,
    description,
  );
}

async function drafting(page, harness, draft) {
  const box = composer(page, "Queue for " + harness.name);
  await box.waitFor();
  await box.fill(draft);
  await box.focus();
  return box;
}

// Cards show their buttons while the pointer or keyboard is on them.
async function reveal(page, index = 0) {
  const card = queued(page).getByRole("listitem").nth(index);
  await card.hover();
  await button(card, "Edit in the message box").waitFor();
  return card;
}

// The queue, whose cards say Steer while a Turn runs.
const queued = (page) => named(page, "list", "Queued messages");

// 0. Answering an open question still sends at once.
async function answerSendsAtOnce(page, capture) {
  await openChat(page, "Open question");
  const box = composer(page, "Answer, or pick above");
  await box.fill("Fail open, and log a warning");
  await box.focus();
  await capture("S0-answer-question");
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => window.steering.calls.length > 0);
  const made = await calls(page);
  assert.deepEqual(
    made.map((call) => call.method),
    ["answer"],
    "Enter answers; nothing is queued or steered",
  );
}

// 1. Enter queues, and the placeholder reads "Queue for <Harness>".
const enterQueues = (key) =>
  async function enterQueues(page, capture) {
    const harness = harnesses[key];
    await openChat(page, "Steer " + harness.name.split(" ")[0]);
    const box = await drafting(page, harness, "Also run the linter");
    assert.equal(
      await box.getAttribute("placeholder"),
      "Queue for " + harness.name,
    );
    await page.keyboard.press("Enter");
    await text(queued(page), "Also run the linter").waitFor();
    await expectCalls(page, [["queue", "Also run the linter"]], "Enter queues");
    await capture(`S1-enter-queues-${key}`);
  };

// 2. Meta+Enter steers a typed draft; the caption says what to expect.
const metaEnterSteers = (key) =>
  async function metaEnterSteers(page, capture) {
    const harness = harnesses[key];
    await openChat(page, "Steer " + harness.name.split(" ")[0]);
    await drafting(page, harness, "Skip the slow tests");
    await page.keyboard.press("Meta+Enter");
    await text(page, harness.caption).waitFor();
    await expectCalls(
      page,
      [["send", "Skip the slow tests"]],
      "Meta+Enter steers",
    );
    const other =
      key === "claude"
        ? "reads this after its current step"
        : "is switching to this";
    assert.equal(
      await page.getByText(other).count(),
      0,
      "Only the harness's caption",
    );
    await capture(`S2-meta-enter-steers-${key}`);
  };

// 3. The caret menu offers Steer now (with its effect) and Queue.
const caretMenu = (key) =>
  async function caretMenu(page, capture) {
    const harness = harnesses[key];
    await openChat(page, "Steer " + harness.name.split(" ")[0]);
    await drafting(page, harness, "Use the staging database");
    await button(page, "More ways to send").click();
    const menu = page.getByRole("menu");
    await menu.waitFor();
    const items = menu.getByRole("menuitem");
    assert.equal(await items.count(), 2);
    await items
      .first()
      .filter({ hasText: /^Steer now/ })
      .waitFor();
    await text(menu, harness.effect).waitFor();
    await items
      .nth(1)
      .filter({ hasText: /^Queue/ })
      .waitFor();
    await capture(`S3-caret-menu-${key}`);
    await items.nth(1).click();
    await expectCalls(
      page,
      [["queue", "Use the staging database"]],
      "Menu Queue queues",
    );
    await drafting(page, harness, "Now use production");
    await button(page, "More ways to send").click();
    await menu.getByRole("menuitem").first().click();
    await text(page, harness.caption).waitFor();
    await expectCalls(
      page,
      [
        ["queue", "Use the staging database"],
        ["send", "Now use production"],
      ],
      "Menu Steer now steers",
    );
  };

// 4. A queued card's Steer steers; so does Meta+Enter on an empty box.
const cardSteers = (key) =>
  async function cardSteers(page, capture) {
    const harness = harnesses[key];
    await openChat(page, "Queued for " + key);
    await text(queued(page), "Also update the changelog").waitFor();
    const first = await reveal(page, 0);
    const steer = button(first, "Steer");
    await steer.hover();
    await text(page, "Steer now: " + harness.effect).waitFor();
    await capture(`S4-queued-cards-${key}`, { keepPointer: true });
    await steer.click();
    await text(page, harness.caption).waitFor();
    await expectCalls(
      page,
      [["sendQueuedNow", "q1"]],
      "Card Steer steers the card",
    );
    await text(queued(page), "Then bump the version").waitFor();
    await text(queued(page), "Also update the changelog").waitFor({
      state: "detached",
    });
    assert.equal(
      await text(queued(page), "Also update the changelog").count(),
      0,
    );
    const box = composer(page, "Queue for " + harness.name);
    await box.focus();
    assert.equal(await box.inputValue(), "");
    await page.keyboard.press("Meta+Enter");
    await page.waitForFunction(() => window.steering.calls.length === 2);
    await expectCalls(
      page,
      [
        ["sendQueuedNow", "q1"],
        ["sendQueuedNow", "q2"],
      ],
      "Empty Meta+Enter steers the top queued card",
    );
    await queued(page).waitFor({ state: "detached" });
    assert.equal(await queued(page).count(), 0, "The queue is empty");
    await capture(`S4-empty-meta-enter-${key}`);
  };

// 5. A refused steer reads as a plain note, and the card says why it queued.
async function refusedSteer(page, capture) {
  await openChat(page, "Refused steer");
  const note = page.getByText(/\/compact\W was not sent into the running turn/);
  await note.waitFor();
  assert.equal(
    await page.getByText(/refused_steer/).count(),
    0,
    "No host marker",
  );
  assert.equal(await note.getAttribute("role"), null, "A note, not an alert");
  await text(
    queued(page),
    "Couldn't steer; queued · a command starts a turn of its own",
  ).waitFor();
  await expectCalls(page, [], "Nothing is sent by showing the notice");
  await capture("S5-refused-steer");
}

// 6. Steer, then Stop: delivery is uncertain and the UI never re-sends.
const steerThenStop = (key) =>
  async function steerThenStop(page, capture) {
    const harness = harnesses[key];
    await openChat(page, "Steer " + harness.name.split(" ")[0]);
    await drafting(page, harness, "Switch to the v2 API");
    await page.keyboard.press("Meta+Enter");
    await text(page, harness.caption).waitFor();
    await button(page, "Stop").click();
    await page.waitForFunction(() => window.steering.calls.length === 2);
    await page.evaluate((id) => window.steering.leaveSteerUncertain(id), key);
    await text(page, `Did ${harness.name} get your message?`).waitFor();
    await button(page, "Send again").waitFor();
    await button(page, "Don't send").waitFor();
    await page.waitForTimeout(1000);
    await expectCalls(
      page,
      [
        ["send", "Switch to the v2 API"],
        ["stop", undefined],
      ],
      "Stop does not re-send the steer",
    );
    await capture(`S6-steer-then-stop-${key}`);
  };

// 7. Queue-only: no caret, no card Steer, and Meta+Enter only queues.
async function queueOnly(page, capture) {
  const plain = { name: "Plainbot" };
  await openChat(page, "No steering");
  await drafting(page, plain, "Wait for the suite");
  assert.equal(await button(page, "More ways to send").count(), 0, "No caret");
  await page.keyboard.press("Meta+Enter");
  await text(queued(page), "Wait for the suite").waitFor();
  await expectCalls(
    page,
    [["queue", "Wait for the suite"]],
    "Meta+Enter only queues",
  );
  const card = await reveal(page);
  assert.equal(await button(card, "Steer").count(), 0, "No card Steer");
  assert.equal(await button(card, "Send now").count(), 0, "No card Send now");
  await capture("S7-queue-only-no-steering");

  await page.getByRole("button", { name: /^Queued without steering/ }).click();
  await text(queued(page), "Also update the changelog").waitFor();
  const seeded = await reveal(page);
  assert.equal(await button(seeded, "Steer").count(), 0);
  assert.equal(await button(seeded, "Send now").count(), 0);
  const box = composer(page, "Queue for Plainbot");
  await box.focus();
  await page.keyboard.press("Meta+Enter");
  await page.waitForTimeout(500);
  await expectCalls(
    page,
    [["queue", "Wait for the suite"]],
    "Empty Meta+Enter steers nothing",
  );

  // An image the harness cannot steer waits like a Queue-only Chat's.
  await page.getByRole("button", { name: /^Queued image/ }).click();
  await text(queued(page), "Why does this fail?").waitFor();
  await queued(page).getByRole("img", { name: "1 file" }).waitFor();
  assert.equal(
    await queued(page).getByText("1 file: failure.png").count(),
    1,
    "Attachment filename stays in QueueCard metadata",
  );
  const picture = await reveal(page);
  assert.equal(
    await button(picture, "Steer").count(),
    0,
    "No Steer for an image",
  );
  assert.equal(await button(picture, "Send now").count(), 0);
  await composer(page, "Queue for Codex").focus();
  await page.keyboard.press("Meta+Enter");
  await page.waitForTimeout(500);
  await expectCalls(
    page,
    [["queue", "Wait for the suite"]],
    "Meta+Enter steers no image",
  );
  await capture("S7-queue-only-image");
}

// The resting ink and the strongest point of the soft band bound the sweep.
async function workingLabelStaysReadable(page) {
  await openChat(page, "Steer Codex");
  const words = text(page, /^Running npm test for /);
  await words.waitFor();
  for (const contrast of ["no-preference", "more"]) {
    await page.emulateMedia({ contrast, reducedMotion: "no-preference" });
    const ratios = await words.evaluate((label) => {
      const band = label.querySelector("[aria-hidden][data-words]");
      if (!band) throw new Error("Missing working shimmer");

      const canvas = document.createElement("canvas");
      const context = canvas.getContext("2d");
      const channels = (color) => {
        context.clearRect(0, 0, 1, 1);
        context.fillStyle = color;
        context.fillRect(0, 0, 1, 1);
        return [...context.getImageData(0, 0, 1, 1).data];
      };
      const luminance = (color) =>
        color.slice(0, 3).reduce((value, channel, index) => {
          const srgb = channel / 255;
          const linear =
            srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
          return value + linear * [0.2126, 0.7152, 0.0722][index];
        }, 0);

      for (let surface = label; surface; surface = surface.parentElement) {
        const background = channels(
          window.getComputedStyle(surface).backgroundColor,
        );
        if (background[3] === 0) continue;
        if (background[3] !== 255)
          throw new Error("Expected an opaque surface");
        const ground = luminance(background);
        return {
          text: luminance(channels(window.getComputedStyle(label).color)),
          highlight: luminance(
            channels(window.getComputedStyle(band, "::before").color),
          ),
          ground,
        };
      }
      throw new Error("Missing working label surface");
    });
    assert(ratios.highlight > ratios.text, "The band lightens the words");
    for (const [ink, value] of [
      ["text", ratios.text],
      ["highlight", ratios.highlight],
    ]) {
      const ratio =
        (Math.max(value, ratios.ground) + 0.05) /
        (Math.min(value, ratios.ground) + 0.05);
      assert(
        ratio >= 4.5,
        `${contrast} working ${ink} contrast: ${ratio.toFixed(2)}:1`,
      );
    }
  }
}

const scenarios = [
  workingLabelStaysReadable,
  answerSendsAtOnce,
  ...["claude", "codex", "antigravity"].flatMap((key) => [
    enterQueues(key),
    metaEnterSteers(key),
    caretMenu(key),
    cardSteers(key),
  ]),
  refusedSteer,
  steerThenStop("claude"),
  steerThenStop("codex"),
  queueOnly,
];

await mkdir(target, { recursive: true });
const outputRoot = values.output ? path.resolve(values.output) : target;
await mkdir(outputRoot, { recursive: true });
const output = await mkdtemp(
  path.join(outputRoot, `steering-visual-${values.browser}-`),
);
log("Steering captures: " + output);

const outDir = await mkdtemp(path.join(target, "steering-assets-"));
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
        name: "ticketd-steering-visual",
        transformIndexHtml: {
          order: "pre",
          handler: (html) =>
            html
              .replace("</head>", '<link rel="icon" href="data:,"></head>')
              .replace(
                'src="/src/main.tsx"',
                'src="/visual/steering-entry.tsx"',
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
    for (const scenario of scenarios) {
      const context = await browser.newContext({
        viewport: { width: 1280, height: 800 },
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
        // WebKit raises this layout notice as a window error. The app's own
        // error report (src/lib/error-report.ts) does not count it either.
        if (!/^ResizeObserver loop /.test(error.message))
          errors.push(error.message);
      });
      try {
        await page.clock.setFixedTime(new Date("2026-11-28T16:00:00Z"));
        await context.addInitScript((theme) => {
          localStorage.setItem(
            "ticketd.preferences",
            JSON.stringify({
              theme,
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
        const shots = [];
        const capture = async (board, { keepPointer = false } = {}) => {
          if (!keepPointer) await page.mouse.move(0, 0);
          await page.evaluate(() => document.fonts.ready);
          await page.screenshot({
            path: path.join(output, theme, board + ".png"),
            animations: "disabled",
          });
          shots.push(board);
          log(theme, board);
        };
        await scenario(page, capture);
        assert.deepEqual(errors, [], "Browser errors");
        assert.deepEqual(
          await page.evaluate(() => window.unknownCommands),
          [],
          "Unseeded bridge commands",
        );
        results.push({
          theme,
          scenario: scenario.name,
          shots,
          calls: await calls(page),
        });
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
        await context.close();
      }
    }
  }
  await writeFile(
    path.join(output, "results.json"),
    JSON.stringify({ browser: values.browser, results }, null, 2),
  );
  log(`Steering check passed in ${values.browser}: ${results.length} runs`);
} finally {
  await browser?.close();
  await server?.close();
  await rm(outDir, { recursive: true, force: true });
}
