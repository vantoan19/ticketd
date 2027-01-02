/* global document, localStorage, window */
import assert from "node:assert/strict";
import { log } from "node:console";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import { URLSearchParams } from "node:url";
import { parseArgs } from "node:util";
import { webkit, chromium } from "playwright";
import { build, preview } from "vite";
import { verifyNarrowMenu } from "./handover-narrow-menu.mjs";
import { checkDetailReflow, detailReflow } from "./handover-detail-reflow.mjs";
import {
  checkNoticeActionEdge,
  checkReflow,
  reflow,
  scaleReflowText,
} from "./handover-reflow.mjs";
import {
  acts,
  screens,
  viewport,
  waitForChatTranscript,
} from "./handover-scenes.mjs";

// Handing a Chat on: every situation of the approved design on the real desktop
// frontend with an invented Workspace and a mocked bridge. It proves each one
// can be reached and shows without an error; the pictures are kept for a person
// to compare. It does not run a Harness or the host.
const desktop = path.resolve(import.meta.dirname, "..");
const target = path.resolve(desktop, "../../target");
const { values } = parseArgs({
  options: {
    browser: { type: "string", default: "webkit" },
    output: { type: "string" },
    only: { type: "string" },
    reflow: { type: "boolean" },
    "detail-reflow": { type: "boolean" },
    "narrow-menu": { type: "boolean" },
  },
});
const browserType = { chromium, webkit }[values.browser];
assert(browserType, "Choose chromium or webkit");

const outputRoot = values.output ? path.resolve(values.output) : target;
await mkdir(outputRoot, { recursive: true });
const output = await mkdtemp(
  path.join(outputRoot, `handover-visual-${values.browser}-`),
);
log("Handover captures: " + output);

await mkdir(target, { recursive: true });
const outDir = await mkdtemp(path.join(target, "handover-assets-"));
const only = values.only?.split(",");
const narrowMenu = values["narrow-menu"];
const detail = values["detail-reflow"];
const visualScenes = detail
  ? detailReflow
  : values.reflow
    ? reflow
    : narrowMenu
      ? []
      : screens;
const failures = [];
let server, browser;
try {
  const configFile = path.join(desktop, "vite.config.ts");
  await build({
    root: desktop,
    configFile,
    logLevel: "error",
    build: { outDir, reportCompressedSize: false },
    plugins: [
      {
        name: "ticketd-handover-visual",
        transformIndexHtml: {
          order: "pre",
          handler: (html) =>
            html
              .replace("</head>", '<link rel="icon" href="data:,"></head>')
              .replace(
                'src="/src/main.tsx"',
                'src="/visual/handover-entry.tsx"',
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
  for (const [
    id,
    scene,
    act,
    width,
    { dark, open, height, reviewer, textScale, fileOnly } = {},
  ] of visualScenes) {
    if (only && !only.includes(id)) continue;
    const context = await browser.newContext({
      // The narrow window has no Chats button to press: it is narrowed after.
      viewport:
        width <= 480
          ? viewport()
          : height
            ? { width, height }
            : viewport(width),
      reducedMotion: "reduce",
      timezoneId: "UTC",
      locale: "en-GB",
      serviceWorkers: "block",
    });
    const page = await context.newPage();
    if (values.reflow || detail) page.setDefaultTimeout(7000);
    const errors = [];
    page.on("pageerror", (error) => {
      // WebKit raises this layout notice as a window error.
      if (!/^ResizeObserver loop /.test(error.message))
        errors.push(error.message);
    });
    try {
      await page.clock.setFixedTime(new Date("2026-12-01T10:46:00Z"));
      await context.addInitScript(
        (theme) => {
          localStorage.setItem(
            "ticketd.preferences",
            JSON.stringify({
              theme,
              setupHidden: true,
              firstRunComplete: true,
            }),
          );
        },
        dark ? "dark" : "light",
      );
      const query = new URLSearchParams({ scene });
      if (open) query.set("away", "");
      if (reviewer) query.set("reviewer", reviewer);
      if (fileOnly) query.set("fileOnly", "");
      await page.goto(`${origin}/?${query}`, {
        waitUntil: "load",
      });
      await page.getByRole("main").waitFor();
      await page
        .getByRole("button", { name: /^Chats/ })
        .first()
        .click();
      await page
        .getByRole("button", {
          name: new RegExp("^" + (open ?? "Payment retries")),
        })
        .first()
        .click();
      await waitForChatTranscript(page, open);
      await page.locator(".chat-composer").waitFor();
      if (width <= 480) {
        await page.setViewportSize(
          height ? { width, height } : viewport(width),
        );
        // The list stands aside once the window is narrow.
        await page
          .getByRole("list", { name: "Chats" })
          .waitFor({ state: "hidden" });
      } else if (height) {
        await page.setViewportSize({ width, height });
      }
      await page.evaluate(() => document.fonts.ready);
      // A person's pick leaves the cursor in the box.
      if (scene.startsWith("picked"))
        await page.locator(".chat-composer textarea").last().focus();
      if (act) await acts[act](page);
      else await page.mouse.move(0, 0);
      const capture = (suffix) =>
        page.screenshot({
          path: path.join(output, id + suffix + ".png"),
          animations: "disabled",
        });
      if (detail) {
        await scaleReflowText(page, textScale);
        await checkDetailReflow(page, id, scene, width, reviewer, capture);
      } else if (values.reflow) {
        await checkReflow(page, { scene, reviewer, textScale }, capture);
      } else if (scene === "picked-signin" || scene === "picked-long") {
        await checkNoticeActionEdge(page);
      }
      await page.screenshot({
        path: path.join(output, id + ".png"),
        animations: "disabled",
      });
      assert.deepEqual(errors, [], "Browser errors");
      assert.deepEqual(
        await page.evaluate(() => window.unknownCommands),
        [],
        "Unseeded bridge commands",
      );
      log(id, scene);
    } catch (error) {
      await page
        .screenshot({ path: path.join(output, id + "-failure.png") })
        .catch(() => {});
      failures.push(`${id} ${scene}: ${error.message} ${errors.join("; ")}`);
    } finally {
      await context.close();
    }
  }
  if (narrowMenu) {
    await verifyNarrowMenu(browser, origin, output);
    log("Narrow handoff menus passed");
  }
  assert.deepEqual(failures, [], "Situations that could not be shown");
} finally {
  await browser?.close();
  await server?.close();
  await rm(outDir, { recursive: true, force: true });
}
