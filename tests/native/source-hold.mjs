import assert from "node:assert/strict";
import { spawnSync, spawn } from "node:child_process";
import console from "node:console";
import { once } from "node:events";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import path from "node:path";
import process from "node:process";
import { URL } from "node:url";
import { remote } from "webdriverio";

const {
  TICKETD_SMOKE_CLI: cli,
  TICKETD_SMOKE_DESKTOP: application,
  TICKETD_SOURCE_EXTENSIONS_DIR: registry,
  TICKETD_TEST_WORKSPACE: workspace,
} = process.env;
assert(cli && application && workspace && registry);
assert.equal(path.dirname(registry), path.dirname(workspace));
for (const target of [registry, workspace]) {
  assert(
    path.isAbsolute(target) && !existsSync(target),
    "Expected a disposable Workspace and extension registry",
  );
}

const provider = "rate-limited-tracker";
const name = "Rate Limited Tracker";
const extension = path.join(path.dirname(workspace), "rate-limited-tracker");
mkdirSync(extension);
copyFileSync(
  new URL("./fixtures/rate-limited-tracker.mjs", import.meta.url),
  path.join(extension, "tracker.mjs"),
);
writeFileSync(
  path.join(extension, "ticketd-source.json"),
  JSON.stringify({
    id: provider,
    version: "0.1.0",
    executable: "node",
    args: ["tracker.mjs"],
    hosts: [],
  }),
);
const attempts = () =>
  Number(readFileSync(path.join(extension, "attempt-count"), "utf8"));
function source(expected, ...args) {
  const result = spawnSync(cli, ["source", ...args], {
    encoding: "utf8",
    timeout: 15000,
  });
  assert.ifError(result.error);
  assert.equal(result.status, expected, result.stderr);
  return JSON.parse(result.stdout);
}

const browser = await remote({
  hostname: "127.0.0.1",
  port: 4444,
  logLevel: "error",
  capabilities: { "tauri:options": { application } },
});
const settingsPage = (id) =>
  `nav[aria-label="Settings sections"] button[data-responsive-navigation="settings-section:${id}"]`;
const card = `//div[@class="settings-shell" and not(@hidden) and .//h1[normalize-space(.)="${name}"]]`;
const syncSection = `${card}//section[.//h2[normalize-space(.)="Sync"]]`;
const syncNow = `${syncSection}//button[normalize-space(.)="Sync now"]`;
const synced = `${syncSection}//span[@role="status" and starts-with(normalize-space(.), "Synced ")]`;
const delayed = `${card}//section[.//h2[normalize-space(.)="Connection"]]//*[@data-health="delayed"]`;
async function click(selector) {
  const element = await browser.$(selector);
  await element.waitForDisplayed({ timeout: 15000 });
  await element.scrollIntoView({ block: "center" });
  await browser.waitUntil(
    async () => (await element.isStable()) && (await element.isClickable()),
    { timeout: 10000, timeoutMsg: `Could not click ${selector}` },
  );
  await element.click();
}

try {
  await browser.waitUntil(() => existsSync(`${workspace}.terminal-ipc.json`), {
    timeout: 15000,
  });
  const link = spawn(cli, ["source", "extension", "link", extension], {
    timeout: 30000,
    stdio: ["ignore", "ignore", "inherit"],
  });
  const linked = once(link, "close");
  await click(
    '//div[@role="dialog"]//button[normalize-space(.)="Link source"]',
  );
  assert.equal((await linked)[0], 0);
  source(0, "add", provider, "--name", name);
  const beforeRefresh = Date.now();
  const failure = source(1, provider, "refresh").failures[0];
  const afterRefresh = Date.now();
  assert.equal(failure.code, "rate_limited");
  assert.equal(failure.retry_after_secs, 3600);
  assert.equal(attempts(), 2);

  const deadlines = await browser.execute(
    (times) =>
      times.map((time) =>
        new Date(time)
          .toLocaleTimeString(undefined, {
            hour: "numeric",
            minute: "2-digit",
          })
          .replace(/\s+/g, " "),
      ),
    [beforeRefresh, afterRefresh].map((time) => time + 3600_000),
  );
  await click(
    'nav[aria-label="Workspace controls"] button[aria-label="Settings"]',
  );
  for (const theme of ["Light", "Dark"]) {
    await click(settingsPage("appearance"));
    await click(
      `//*[@role="radiogroup" and @aria-label="Theme"]//button[@role="radio" and normalize-space(.)="${theme}"]`,
    );
    await (
      await browser.$(`html[data-theme="${theme.toLowerCase()}"]`)
    ).waitForExist();
    await click(settingsPage("ticket-sources"));
    await click(`//tbody//button[.//span[normalize-space(text())="${name}"]]`);

    const expectedStatus = `${name} sync is delayed`;
    await browser.waitUntil(
      async () => {
        const status = await browser.$(delayed);
        return (
          (await status.isDisplayed()) &&
          (await status.getText()) === expectedStatus
        );
      },
      {
        timeout: 15000,
        timeoutMsg: `The connection did not show ${expectedStatus}`,
      },
    );
    const sync = await browser.$(syncSection);
    const action = await browser.$(syncNow);
    await action.waitForEnabled();
    await action.scrollIntoView({ block: "center" });
    await sync.waitForStable();
    const description = (await sync.getText()).replace(/\s+/g, " ");
    assert(
      deadlines.some((time) =>
        description.includes(
          `Paused until ${time}. Select Sync now to retry immediately and clear the pause on success.`,
        ),
      ),
      description,
    );
    await browser.saveScreenshot(
      `native-source-hold-${theme.toLowerCase()}.png`,
    );
  }

  assert.equal(attempts(), 2, "Automatic sync must honor the hold");
  await click(syncNow);
  await browser.waitUntil(
    async () => {
      const sync = await browser.$(syncSection);
      return (
        attempts() === 3 &&
        (await (await browser.$(synced)).isDisplayed()) &&
        !(await sync.getText()).includes("Paused until") &&
        !(await (await browser.$(delayed)).isExisting())
      );
    },
    {
      timeout: 15000,
      timeoutMsg: "Sync now did not clear the hold and report Synced",
    },
  );
  await (await browser.$(syncNow)).scrollIntoView({ block: "center" });
  await browser.saveScreenshot("native-source-hold-recovered.png");
  console.log(
    "Source hold: visible in Light and Dark, then cleared by Sync now",
  );
} catch (error) {
  try {
    writeFileSync(
      "native-source-hold-failure.html",
      await browser.getPageSource(),
    );
    await browser.saveScreenshot("native-source-hold-failure.png");
  } catch (diagnosticError) {
    console.error(
      "Could not capture source hold smoke diagnostics",
      diagnosticError,
    );
  }
  throw error;
} finally {
  await browser.deleteSession();
}
