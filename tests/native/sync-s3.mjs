import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, writeFileSync } from "node:fs";
import path from "node:path";
import { remote } from "webdriverio";

const {
  AWS_PROFILE: profile,
  TICKETD_S3_TEST_ENDPOINT: endpoint,
  TICKETD_SMOKE_CLI: cli,
  TICKETD_SMOKE_DESKTOP: application,
  TICKETD_SMOKE_S3_BUCKET: bucket,
  TICKETD_TEST_WORKSPACE: workspace,
} = process.env;
assert(cli && application && workspace && bucket && profile && endpoint);
assert.match(endpoint, /^http:\/\/127\.0\.0\.1:\d+$/);
assert(
  path.isAbsolute(workspace) && !existsSync(workspace),
  "Expected a new smoke Workspace",
);

const commandOptions = { encoding: "utf8", timeout: 15000 };
const aws = (...args) =>
  execFileSync(
    "aws",
    ["--endpoint-url", endpoint, "--profile", profile, ...args],
    commandOptions,
  );
const title = "S3 native smoke ticket";
const ticket = JSON.parse(execFileSync(cli, ["create", title], commandOptions));

const controls = 'nav[aria-label="Workspace controls"]';
const popup = '[role="dialog"][data-variant="status"]';
const settings = `${controls} button[aria-label="Settings"]`;
const settingsBack = 'button[data-responsive-navigation="settings-back"]';
const settingsPage = (id) =>
  `nav[aria-label="Settings sections"] button[data-responsive-navigation="settings-section:${id}"]`;
const syncStatus = `${controls} button[data-sync-status-trigger]`;
const savedPoint =
  '[role="group"][aria-label="Restore points"] button[aria-label^="Restore…"][aria-label$=", Saved by you"]';

async function withDesktop(run) {
  const browser = await remote({
    hostname: "127.0.0.1",
    port: 4444,
    logLevel: "error",
    capabilities: { "tauri:options": { application } },
  });
  try {
    await run(browser);
  } catch (error) {
    try {
      writeFileSync("native-failure.html", await browser.getPageSource());
      await browser.saveScreenshot("native-failure.png");
    } catch (diagnosticError) {
      console.error("Could not capture S3 smoke diagnostics", diagnosticError);
    }
    throw error;
  } finally {
    await browser.deleteSession();
  }
}

async function click(browser, selector, timeout = 10000) {
  const element = await browser.$(selector);
  await element.waitForDisplayed({ timeout });
  await browser.waitUntil(
    async () => (await element.isStable()) && (await element.isClickable()),
    { timeout, timeoutMsg: `Could not click ${selector}` },
  );
  await element.click();
}

async function expectManualRestorePoint(browser) {
  await click(browser, settings);
  await click(browser, settingsPage("backups-export"));
  await (await browser.$(savedPoint)).waitForDisplayed({ timeout: 15000 });
  assert.equal((await browser.$$(savedPoint)).length, 1);
}

await withDesktop(async (browser) => {
  await click(
    browser,
    `${controls} button[aria-label="Sync status: Not syncing yet"]`,
    15000,
  );
  await (await browser.$(popup)).waitForDisplayed();
  await browser.keys(["ArrowDown"]);
  await (
    await browser.$(`${popup} button[aria-label="Google Drive"]:focus`)
  ).waitForExist();
  await browser.keys(["ArrowRight"]);
  await click(
    browser,
    '//section[@aria-label="Google Drive details"]//button[normalize-space(.)="Use S3 instead"]',
  );
  await click(browser, "button=Continue");

  // The only profile is picked automatically. The bucket list comes from MinIO.
  await click(browser, 'button#s3-bucket[role="combobox"]', 15000);
  await click(browser, `[role="option"][title="${bucket}"]`);
  await click(browser, "button=Connect S3");
  // Start with this Workspace is the default for a Workspace that has tickets.
  // Connecting an empty bucket then starts the first upload automatically.
  await browser.waitUntil(
    () =>
      browser.execute((bucket) => {
        const status = document.querySelector(
          '[role="group"][aria-label="Sync status"]',
        );
        return (
          status?.querySelector('[data-slot="status-label"]')?.textContent ===
            "Synced" && status.textContent.includes(`s3://${bucket}/ticketd/`)
        );
      }, bucket),
    {
      timeout: 60000,
      timeoutMsg: "Workspace sync did not report Synced for the MinIO bucket",
    },
  );
  const keys = JSON.parse(
    aws(
      "s3api",
      "list-objects-v2",
      "--bucket",
      bucket,
      "--prefix",
      "ticketd/",
      "--query",
      "Contents[].Key",
      "--output",
      "json",
    ),
  );
  const key = keys?.find((name) => name.endsWith(`/tickets/${ticket.id}.md`));
  assert(key, "Expected the synthetic ticket in the MinIO bucket");
  const markdown = aws("s3", "cp", `s3://${bucket}/${key}`, "-");
  assert(
    markdown.includes(`title: "${title}"`),
    "MinIO object did not contain the synthetic title",
  );
  console.log(
    "Workspace sync: native S3 setup uploaded the synthetic ticket to MinIO",
  );

  await click(browser, settingsBack);
  await click(browser, syncStatus);
  await click(browser, `${popup} button[aria-label="Backups"]`);
  await click(browser, `${popup} button[aria-label="Back up now"]`);
  await browser.keys(["Escape"]);
  await (await browser.$(popup)).waitForDisplayed({ reverse: true });
  await expectManualRestorePoint(browser);
});

await withDesktop(async (browser) => {
  await expectManualRestorePoint(browser);
  console.log(
    "Backups: Back up now saved exactly one manual restore point, visible after desktop reopen",
  );

  // Keep visual evidence optional so it does not mask the completed checks.
  try {
    for (const theme of ["Light", "Dark"]) {
      await click(browser, settingsPage("appearance"));
      await click(
        browser,
        `//*[@role="radiogroup" and @aria-label="Theme"]//button[@role="radio" and normalize-space(.)="${theme}"]`,
      );
      await (
        await browser.$(`html[data-theme="${theme.toLowerCase()}"]`)
      ).waitForExist();
      await click(browser, settingsBack);
      await click(browser, syncStatus);
      await click(browser, `${popup} button[aria-label="S3"]`);
      const card = await browser.$(`${popup} section[aria-label="S3 details"]`);
      await card.waitForDisplayed();
      await card.waitForStable();
      await browser.saveScreenshot(`native-s3-${theme.toLowerCase()}.png`);
      await browser.keys(["Escape"]);
      await (await browser.$(popup)).waitForDisplayed({ reverse: true });
      await click(browser, settings);
    }
  } catch (error) {
    console.warn("Could not capture native S3 screenshots", error);
  }
});
