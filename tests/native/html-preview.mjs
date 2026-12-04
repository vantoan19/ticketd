import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createServer as createPortReservation } from "node:net";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { remote } from "webdriverio";

const {
  TICKETD_SMOKE_CLI: cli,
  TICKETD_SMOKE_DESKTOP: application,
  TICKETD_TEST_WORKSPACE: workspace,
  TICKETD_SMOKE_EDGE_DRIVER: edgeDriver,
} = process.env;
const windows = process.platform === "win32";
const debuggerPort = Number(process.env.TICKETD_SMOKE_WEBVIEW2_PORT);
assert(
  windows || process.platform === "linux",
  "Expected WebView2 or WebKitGTK",
);
assert(
  cli && application && workspace,
  "Missing native smoke application or workspace paths",
);
assert(
  [cli, application, workspace].every((filename) => path.isAbsolute(filename)),
  "Native smoke paths must be absolute",
);
assert(
  existsSync(cli) && existsSync(application),
  "Build the native debug executables first",
);
assert(!existsSync(workspace), "Expected a new smoke Workspace");
assert(
  !windows ||
    (edgeDriver && path.isAbsolute(edgeDriver) && existsSync(edgeDriver)),
  "Provide the absolute path to a matching Microsoft Edge WebDriver",
);
assert(
  !windows ||
    (Number.isInteger(debuggerPort) &&
      debuggerPort > 0 &&
      debuggerPort <= 65535),
  "Provide the WebView2 port from the smoke build configuration",
);
const fixtureDirectory = path.join(path.dirname(workspace), "fixtures");
// Requiring a new fixture directory prevents a rerun from reusing old attachments.
mkdirSync(fixtureDirectory, { recursive: false });
const commandOptions = { encoding: "utf8", timeout: 15000 };
const children = [];
const fixtureNames = [
  "native-report.html",
  "native-invalid-report.html",
  "native-bundle.zip",
  "native-image.png",
];
const httpsReportUrl =
  "https://reports.example.invalid/report?edition=one#summary";
const mailtoReportUrl = "mailto:qa@example.invalid?subject=Native%20report";

async function waitForServer(url, child, ready = () => true) {
  const deadline = Date.now() + 30000;
  let lastError;
  while (Date.now() < deadline) {
    if (child?.exitCode != null) {
      throw new Error(
        `Native smoke process exited with status ${child.exitCode} before ${url} was ready`,
      );
    }
    try {
      const response = await fetch(url, { signal: AbortSignal.timeout(1000) });
      if (response.ok) {
        const data = await response.json();
        if (ready(data)) return data;
        lastError = new Error("The service did not report the expected state");
      } else {
        lastError = new Error(`HTTP ${response.status}`);
      }
    } catch (error) {
      lastError = error;
    }
    await delay(250);
  }
  throw new Error(`Native smoke service did not become ready at ${url}`, {
    cause: lastError,
  });
}

async function startWindowsProcess(binary, args, env) {
  const child = spawn(binary, args, {
    env,
    stdio: ["ignore", "inherit", "inherit"],
  });
  await once(child, "spawn");
  children.push(child);
  return child;
}

async function reservePort() {
  const reservation = createPortReservation().listen(0, "127.0.0.1");
  await once(reservation, "listening");
  return reservation;
}

function seedFiles(localUrl) {
  writeFileSync(
    path.join(fixtureDirectory, "native-report.html"),
    `<!doctype html>
<meta charset="utf-8">
<title>Native HTML report</title>
<style>#fit-panel[data-expanded] { width: 4096px; height: 1px; }</style>
<div id="fit-panel" data-expanded></div>
<div id="app"></div>
<p><a href="HTTPS://REPORTS.EXAMPLE.INVALID:443/report?edition=one#summary">Report website</a></p>
<p><a href="${mailtoReportUrl}">Email report team</a></p>
<script type="module">
  const button = document.createElement("button");
  button.textContent = "Run report";
  document.querySelector("#app").append(button);
  button.addEventListener("click", async () => {
    history.replaceState({}, "", "#ran");
    button.textContent = "Report ran";
    const frame = document.createElement("iframe");
    frame.src = URL.createObjectURL(new Blob(["<p>Nested <strong>pre</strong>view</p>"], { type: "text/html" }));
    frame.addEventListener("load", () => {
      document.body.dataset.blob = frame.contentDocument?.body?.textContent;
      document.body.dataset.nestedIpc = typeof frame.contentWindow.__TAURI_INTERNALS__;
      document.body.dataset.nestedWryIpc = typeof frame.contentWindow.ipc;
      document.body.dataset.nestedWebKitIpc = typeof frame.contentWindow.webkit?.messageHandlers?.ipc;
      URL.revokeObjectURL(frame.src);
    });
    document.body.append(frame);
    document.body.dataset.ipc = typeof window.__TAURI_INTERNALS__;
    document.body.dataset.wryIpc = typeof window.ipc;
    document.body.dataset.webKitIpc = typeof window.webkit?.messageHandlers?.ipc;
    try {
      await fetch(${JSON.stringify(localUrl)}, { signal: AbortSignal.timeout(2500) });
      document.body.dataset.localOrigin = "reachable";
    } catch (error) {
      document.body.dataset.localOrigin = error.name === "TypeError" ? "refused" : error.name;
    }
  });
</script>`,
  );

  writeFileSync(
    path.join(fixtureDirectory, "native-invalid-report.html"),
    Buffer.concat([
      Buffer.from("<!doctype html><p>Invalid encoding "),
      Buffer.of(0xff),
    ]),
  );

  const bundle = path.join(fixtureDirectory, "native-bundle.zip");
  const files = {
    "wrapper/index.html": `<!doctype html><meta charset="utf-8"><title>Native bundle</title>
<link rel="stylesheet" href="assets/report.css">
<style id="bundle-theme">:root { color-scheme: light; } head { color-scheme: light; }</style>
<p id="bundle">Loading</p><script type="module" src="assets/report.mjs"></script>`,
    "wrapper/history.html": "<!doctype html><p>History destination</p>",
    "wrapper/assets/report.mjs": `document.querySelector("#bundle").textContent = "ZIP module loaded";`,
    "wrapper/assets/report.css": `#bundle { color: rgb(23, 54, 87); }`,
  };
  execFileSync(
    windows ? "python" : "python3",
    [
      "-c",
      "import json, sys, zipfile\nwith zipfile.ZipFile(sys.argv[1], 'w', compression=zipfile.ZIP_DEFLATED) as archive:\n for filename, contents in json.load(sys.stdin).items():\n  archive.writestr(filename, contents)\n",
      bundle,
    ],
    { ...commandOptions, input: JSON.stringify(files) },
  );

  writeFileSync(
    path.join(fixtureDirectory, "native-image.png"),
    Buffer.from(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGMQNwsHAAEMAKWq93jUAAAAAElFTkSuQmCC",
      "base64",
    ),
  );
  for (const filename of fixtureNames) {
    execFileSync(
      cli,
      ["attachment", "add", "--local", path.join(fixtureDirectory, filename)],
      commandOptions,
    );
  }
}

async function click(browser, selector) {
  const item = await browser.$(selector);
  await item.waitForDisplayed({ timeout: 15000 });
  await browser.waitUntil(
    async () => (await item.isStable()) && (await item.isClickable()),
    { timeout: 10000, timeoutMsg: `Could not click ${selector}` },
  );
  await item.click();
}

async function openFile(browser, name) {
  const selector = `button[data-slot="attachment-row"][aria-label="${name}"]`;
  if (!(await (await browser.$(selector)).isDisplayed())) {
    const compactBack = await browser.$('button[aria-label="Back to Files"]');
    if (await compactBack.isDisplayed()) await compactBack.click();
  }
  await click(browser, selector);
}

async function inPreview(browser, name, check) {
  await openFile(browser, name);
  const iframe = await browser.$(
    `section[aria-label="File preview"] iframe[aria-label="Report: ${name}"][src^="http://127.0.0.1:"]`,
  );
  await iframe.waitForDisplayed({ timeout: 15000 });
  const sandbox = (await iframe.getAttribute("sandbox"))?.split(/\s+/).sort();
  assert.deepEqual(sandbox, [
    "allow-forms",
    "allow-modals",
    "allow-same-origin",
    "allow-scripts",
  ]);
  await browser.switchFrame(iframe);
  try {
    await check(iframe);
  } finally {
    await browser.switchFrame(null);
  }
}

async function capture(browser, label) {
  try {
    await browser?.saveScreenshot(`native-html-preview-${label}.png`);
  } catch (error) {
    console.warn(
      `Could not capture native preview screenshot (${label})`,
      error,
    );
  }
}

async function checkReportCanvas(browser, iframe, scheme) {
  let screenshot;
  await browser.waitUntil(
    async () => {
      screenshot = await browser.takeElementScreenshot(iframe.elementId);
      const pixel = await browser.execute(async (png) => {
        const image = new Image();
        image.src = "data:image/png;base64," + png;
        await image.decode();
        const sample = document.createElement("canvas");
        sample.width = 1;
        sample.height = 1;
        const context = sample.getContext("2d");
        // The center of the ZIP page contains only the composed backdrop.
        context.drawImage(
          image,
          -Math.floor(image.width / 2),
          -Math.floor(image.height / 2),
        );
        return Array.from(context.getImageData(0, 0, 1, 1).data);
      }, screenshot);
      const [red, green, blue, alpha] = pixel;
      return (
        alpha === 255 &&
        [red, green, blue].every((channel) =>
          scheme === "dark" ? channel < 100 : channel > 200,
        )
      );
    },
    { timeout: 10000, timeoutMsg: `The ZIP did not paint a ${scheme} canvas` },
  );
  writeFileSync(
    `native-html-preview-bundle-canvas-${scheme}.png`,
    Buffer.from(screenshot, "base64"),
  );
}

async function readTrustedAttachments(browser, useFallback = false) {
  return browser.execute(async (useFallback) => {
    if (window !== window.top) throw new Error("Expected the desktop shell");
    const originalFetch = window.fetch;
    // A trusted read must still work when Tauri's custom protocol is unavailable.
    if (useFallback) {
      window.fetch = (input, options) => {
        if (
          typeof input === "string" &&
          /^(ipc:|https?:\/\/ipc\.localhost\/)/.test(input)
        ) {
          return Promise.reject(new Error("Synthetic IPC transport failure"));
        }
        return originalFetch.call(window, input, options);
      };
    }
    try {
      const files = await window.__TAURI_INTERNALS__.invoke(
        "list_attachments",
        {
          limit: 50,
          offset: 0,
        },
      );
      return files.map((file) => file.display_name).sort();
    } finally {
      if (useFallback) window.fetch = originalFetch;
    }
  }, useFallback);
}

async function clickReportLink(browser, iframe, label) {
  await browser.switchFrame(iframe);
  let point;
  try {
    const link = await browser.$(`a=${label}`);
    await link.waitForDisplayed({ timeout: 10000 });
    point = await browser.execute((anchor) => {
      anchor.scrollIntoView({ block: "nearest", inline: "nearest" });
      const box = anchor.getBoundingClientRect();
      return { x: box.left + box.width / 2, y: box.top + box.height / 2 };
    }, link);
  } finally {
    await browser.switchFrame(null);
  }
  // Switch back before the pointer gesture. WebKit's WebDriver can update
  // window focus on a context switch while the report's message is pending.
  const target = await browser.execute(
    (frame, point) => {
      const box = frame.getBoundingClientRect();
      const x = Math.round(
        box.left + (point.x * box.width) / frame.clientWidth,
      );
      const y = Math.round(
        box.top + (point.y * box.height) / frame.clientHeight,
      );
      if (document.elementFromPoint(x, y) !== frame)
        throw new Error("The report frame is not under the link's click point");
      return { x, y };
    },
    iframe,
    point,
  );
  await browser
    .action("pointer")
    .move({ origin: "viewport", ...target })
    .down()
    .up()
    .perform();
}

async function checkExternalLinks(browser, iframe, expectedAttachments) {
  const [, , token] = new URL(await iframe.getAttribute("src")).pathname.split(
    "/",
  );
  assert.match(token, /^[0-9a-f]{64}$/);
  const gtkReport = windows ? null : iframe;
  await browser.execute((reportFrame) => {
    if (window !== window.top) throw new Error("Expected the desktop shell");
    const { convertFileSrc, runCallback } = window.__TAURI_INTERNALS__;
    const opener = "open_html_preview_link";
    const list = "list_attachments";
    const openerIpc = convertFileSrc(opener, "ipc");
    const listIpc = convertFileSrc(list, "ipc");
    const originalFetch = window.fetch;
    const originalDispatch = document.dispatchEvent;
    const reportOrigin = reportFrame ? new URL(reportFrame.src).origin : null;
    const readLinkState = (messageReceived) => ({
      messageReceived,
      frameActive: document.activeElement === reportFrame,
      documentFocused: document.hasFocus(),
      transientActivation: navigator.userActivation?.isActive === true,
    });
    const noteLinkMessage = (event) => {
      if (
        event.source === reportFrame.contentWindow &&
        event.origin === reportOrigin &&
        event.data?.type === "open-external"
      )
        smoke.linkAtReceipt = readLinkState(true);
    };
    const smoke = {
      calls: [],
      transportActive: false,
      linkAtReceipt: null,
      linkDiagnostic() {
        return smoke.linkAtReceipt ?? readLinkState(false);
      },
      restore() {
        window.fetch = originalFetch;
        if (reportFrame) {
          delete document.dispatchEvent;
          window.removeEventListener("message", noteLinkMessage, true);
        }
        delete window.ticketdSmokeExternalLinks;
      },
    };
    window.ticketdSmokeExternalLinks = smoke;
    const interceptFetch = (input, options) => {
      if (input === openerIpc) {
        smoke.calls.push(JSON.parse(options.body));
        return Promise.resolve(
          new Response("null", {
            headers: {
              "content-type": "application/json",
              "Tauri-Response": "ok",
            },
          }),
        );
      }
      const response = originalFetch.call(window, input, options);
      if (input !== listIpc) return response;
      return response.then((result) => {
        smoke.transportActive = result.headers.get("Tauri-Response") === "ok";
        return result;
      });
    };
    window.fetch = interceptFetch;
    if (window.fetch !== interceptFetch)
      throw new Error("Could not intercept custom-protocol IPC");
    // WebKitGTK can already be using Wry's isolated fallback when the smoke starts.
    if (reportFrame) {
      const interceptDispatch = function (event) {
        if (event.type === "wry:ipc" && typeof event.detail === "string") {
          const { cmd, payload, callback } = JSON.parse(event.detail);
          if (cmd === opener) {
            smoke.calls.push(payload);
            queueMicrotask(() => runCallback(callback, null));
            return true;
          }
          if (cmd === list) smoke.transportActive = true;
        }
        return originalDispatch.call(this, event);
      };
      document.dispatchEvent = interceptDispatch;
      if (document.dispatchEvent !== interceptDispatch)
        throw new Error("Could not intercept Wry fallback IPC");
      window.addEventListener("message", noteLinkMessage, true);
    }
  }, gtkReport);

  const prompt =
    '//section[@aria-label="File preview"]//h3[normalize-space(.)="Open external link?"]/ancestor::section[@aria-labelledby][1]';
  const openRequests = () =>
    browser.execute(() => window.ticketdSmokeExternalLinks.calls);
  async function verifyTransport() {
    await browser.execute(() => {
      window.ticketdSmokeExternalLinks.transportActive = false;
      window.ticketdSmokeExternalLinks.linkAtReceipt = null;
    });
    assert.deepEqual(
      await readTrustedAttachments(browser),
      expectedAttachments,
    );
    assert.equal(
      await browser.execute(
        () => window.ticketdSmokeExternalLinks.transportActive,
      ),
      true,
      "Expected trusted commands to use the interceptable IPC transport",
    );
  }
  const expectedRequests = [];
  let nextActivationAt = 0;
  try {
    for (const [label, url, action] of [
      ["Report website", httpsReportUrl, "Cancel"],
      ["Report website", httpsReportUrl, "Open link"],
      ["Email report team", mailtoReportUrl, "Open link"],
    ]) {
      await verifyTransport();
      // Successive link requests respect the viewer's admission interval.
      await browser.waitUntil(() => performance.now() >= nextActivationAt, {
        timeout: 2000,
        interval: 50,
      });
      await clickReportLink(browser, iframe, label);
      nextActivationAt = performance.now() + 1000;
      const confirmation = await browser.$(prompt);
      await confirmation.waitForDisplayed({ timeout: 10000 });
      assert.equal(
        await browser.execute(
          (section, destination) =>
            Array.from(section.querySelectorAll("p")).some(
              (paragraph) =>
                paragraph.textContent === destination &&
                !paragraph.querySelector("a"),
            ),
          confirmation,
          url,
        ),
        true,
        `Expected the exact destination as plain text: ${url}`,
      );
      const cancel = await confirmation.$("button=Cancel");
      await browser.waitUntil(
        () =>
          browser.execute(
            (button) => document.activeElement === button,
            cancel,
          ),
        { timeout: 10000, timeoutMsg: "Cancel did not receive focus" },
      );
      assert.deepEqual(await openRequests(), expectedRequests);
      if (action === "Cancel") await capture(browser, "external-link");
      if (windows && action === "Open link") await verifyTransport();
      await click(browser, `${prompt}//button[normalize-space(.)="${action}"]`);
      await (
        await browser.$(prompt)
      ).waitForDisplayed({
        timeout: 10000,
        reverse: true,
      });
      if (action === "Open link") expectedRequests.push({ token, url });
      assert.deepEqual(await openRequests(), expectedRequests);
    }
  } catch (error) {
    if (!windows) {
      await browser
        .execute(() => window.ticketdSmokeExternalLinks.linkDiagnostic())
        .then(
          (state) => console.error("WebKitGTK report link state", state),
          () => console.error("Could not read WebKitGTK report link state"),
        );
    }
    throw error;
  } finally {
    await browser.execute(() => window.ticketdSmokeExternalLinks.restore());
  }
}

let localRequests = 0;
const local = createServer((_request, response) => {
  localRequests += 1;
  response.writeHead(200, {
    "Access-Control-Allow-Origin": "*",
    "Content-Type": "text/plain",
  });
  response.end("Ordinary local smoke fixture");
});
local.listen(0, "127.0.0.1");
let browser;
let failed = false;
try {
  await once(local, "listening");
  const localUrl = `http://127.0.0.1:${local.address().port}/ordinary-local-fixture`;
  assert.equal(
    await (await fetch(localUrl, { signal: AbortSignal.timeout(2000) })).text(),
    "Ordinary local smoke fixture",
  );
  const baselineLocalRequests = localRequests;
  seedFiles(localUrl);

  let driverPort = 4444; // tauri-driver in the Linux smoke runner
  let debuggerAddress;
  let driver;
  // WebView2 attach mode keeps EdgeDriver from having to launch the native app.
  if (windows) {
    debuggerAddress = `127.0.0.1:${debuggerPort}`;
    const desktop = await startWindowsProcess(application, [], process.env);
    const info = await waitForServer(
      `http://${debuggerAddress}/json/version`,
      desktop,
      (version) => typeof version.Browser === "string",
    );
    console.log(`WebView2 debugger reports ${info.Browser}`);
    await waitForServer(
      `http://${debuggerAddress}/json/list`,
      desktop,
      (targets) =>
        targets.some(
          ({ type, url }) =>
            type === "page" && /^https?:\/\/tauri\.localhost\//.test(url),
        ),
    );
    const driverReservation = await reservePort();
    driverPort = driverReservation.address().port;
    driverReservation.close();
    driver = await startWindowsProcess(edgeDriver, [`--port=${driverPort}`], {
      ...process.env,
      MSEDGEDRIVER_TELEMETRY_OPTOUT: "1",
    });
  }
  await waitForServer(`http://127.0.0.1:${driverPort}/status`, driver);
  browser = await remote({
    hostname: "127.0.0.1",
    port: driverPort,
    logLevel: "error",
    connectionRetryCount: 0,
    connectionRetryTimeout: 30000,
    capabilities: windows
      ? {
          browserName: "webview2",
          "ms:edgeOptions": { debuggerAddress },
          "wdio:enforceWebDriverClassic": true,
        }
      : {
          "tauri:options": { application },
          "wdio:enforceWebDriverClassic": true,
        },
  });
  const engine = windows ? "WebView2" : "WebKitGTK";
  console.log(
    `${engine} ${browser.capabilities.browserVersion ?? "version unavailable"}`,
  );
  await click(
    browser,
    '//nav[@aria-label="Context"]//button[normalize-space(.)="Files"]',
  );
  await click(
    browser,
    '//*[@role="radio" and (normalize-space(.)="Recent" or @aria-label="Recent")]',
  );
  const expectedAttachments = [...fixtureNames].sort();
  assert.deepEqual(await readTrustedAttachments(browser), expectedAttachments);
  await inPreview(browser, "native-report.html", async (iframe) => {
    await browser.waitUntil(() => browser.execute(() => innerWidth >= 4096), {
      timeout: 10000,
      timeoutMsg: "Fit did not make room for the expanded report",
    });
    await browser.execute(() =>
      document.querySelector("#fit-panel").removeAttribute("data-expanded"),
    );
    await browser.waitUntil(() => browser.execute(() => innerWidth < 4096), {
      timeout: 10000,
      timeoutMsg:
        "Fit did not shrink after the report collapsed its wide panel",
    });
    await browser.switchFrame(null);
    const scale = await browser.$(
      'section[aria-label="File preview"] button[aria-label="Actual size (100%)"]',
    );
    await browser.waitUntil(async () => (await scale.getText()) === "100%", {
      timeout: 10000,
      timeoutMsg: "Fit did not settle at 100% after the panel collapsed",
    });
    await browser.switchFrame(iframe);
    await click(browser, "button=Run report");
    await browser.waitUntil(
      () =>
        browser.execute(
          () =>
            document.body.dataset.blob === "Nested preview" &&
            !!document.body.dataset.localOrigin,
        ),
      {
        timeout: 10000,
        timeoutMsg:
          "Preview could not load a nested blob frame or complete the local-origin check",
      },
    );
    const result = await browser.execute(() => ({
      label: document.querySelector("button")?.textContent,
      hash: location.hash,
      ipc: document.body.dataset.ipc,
      wryIpc: document.body.dataset.wryIpc,
      webKitIpc: document.body.dataset.webKitIpc,
      nestedIpc: document.body.dataset.nestedIpc,
      nestedWryIpc: document.body.dataset.nestedWryIpc,
      nestedWebKitIpc: document.body.dataset.nestedWebKitIpc,
      localOrigin: document.body.dataset.localOrigin,
    }));
    assert.deepEqual(result, {
      label: "Report ran",
      hash: "#ran",
      ipc: "undefined",
      wryIpc: "undefined",
      webKitIpc: "undefined",
      nestedIpc: "undefined",
      nestedWryIpc: "undefined",
      nestedWebKitIpc: "undefined",
      localOrigin: "refused",
    });
    assert.equal(
      localRequests,
      baselineLocalRequests,
      "The local fixture received a preview request",
    );
    await browser.switchFrame(null);
    await checkExternalLinks(browser, iframe, expectedAttachments);
  });
  await capture(browser, "report");
  const findButton =
    'section[aria-label="File preview"] button[aria-label="Find in page"]';
  await click(browser, findButton);
  const find = await browser.$('input[aria-label="Find in page"]');
  await find.waitForDisplayed({ timeout: 10000 });
  await find.setValue("Nested preview");
  await browser.waitUntil(
    () =>
      browser.execute(
        () =>
          document.querySelector('[role="search"] [role="status"]')
            ?.textContent === "1 of 1",
      ),
    {
      timeout: 10000,
      timeoutMsg:
        "Find did not match the visible text in the nested blob frame",
    },
  );
  await click(browser, 'button[aria-label="Close find"]');
  await inPreview(browser, "native-bundle.zip", async (iframe) => {
    await (await browser.$("#bundle")).waitForDisplayed({ timeout: 10000 });
    await browser.waitUntil(
      () =>
        browser.execute(() => {
          const report = document.querySelector("#bundle");
          return (
            report.textContent === "ZIP module loaded" &&
            getComputedStyle(report).color === "rgb(23, 54, 87)"
          );
        }),
      { timeout: 10000, timeoutMsg: "ZIP module and stylesheet did not load" },
    );
    for (const scheme of ["light", "dark"]) {
      await browser.execute((scheme) => {
        document
          .querySelector("#bundle-theme")
          .sheet.cssRules[0].style.setProperty("color-scheme", scheme);
      }, scheme);
      await browser.switchFrame(null);
      await checkReportCanvas(browser, iframe, scheme);
      await browser.switchFrame(iframe);
    }
    await browser.execute(() => history.replaceState({}, "", "history.html"));
  });
  await (
    await browser.$('button[aria-label="Page: history.html"]')
  ).waitForDisplayed({ timeout: 10000 });
  await capture(browser, "bundle");
  await openFile(browser, "native-image.png");
  await browser.waitUntil(
    () =>
      browser.execute(() => {
        const image = document.querySelector(
          'section[aria-label="File preview"] img[alt="native-image.png"]',
        );
        return (
          image?.naturalWidth === 1 &&
          image.naturalHeight === 1 &&
          /^(attachment-media:|https?:\/\/attachment-media\.localhost\/)/.test(
            image.src,
          )
        );
      }),
    {
      timeout: 10000,
      timeoutMsg:
        "Files did not render the passive image through its native media protocol",
    },
  );
  await capture(browser, "image");
  await openFile(browser, "native-invalid-report.html");
  const invalid = await browser.$('section[aria-label="File information"]');
  await invalid.waitForDisplayed({ timeout: 10000 });
  assert.match(await invalid.getText(), /not encoded as UTF-8/);
  await (
    await invalid.$("button=Export…")
  ).waitForDisplayed({ timeout: 10000 });
  assert.equal(
    await browser.$('section[aria-label="File preview"] iframe').isExisting(),
    false,
  );
  await capture(browser, "invalid-html");
  if (!windows) {
    assert.deepEqual(
      await readTrustedAttachments(browser, true),
      expectedAttachments,
    );
    console.log("WebKitGTK isolated IPC fallback read the synthetic Workspace");
  }
  console.log(
    `${engine} rendered interactive HTML, relative ZIP assets, and passive image media. The shell read its attachments and confirmed external links. The preview and nested frame lacked Tauri, Wry and WebKit IPC, and the local origin was refused.`,
  );
} catch (error) {
  failed = true;
  await capture(browser, "failure");
  throw error;
} finally {
  const cleanupErrors = [];
  try {
    await browser?.deleteSession();
  } catch (error) {
    cleanupErrors.push(error);
  }
  local.close();
  local.closeAllConnections();
  for (const child of children.reverse()) {
    if (child.exitCode === null && child.signalCode === null) {
      try {
        execFileSync("taskkill.exe", ["/PID", String(child.pid), "/T", "/F"], {
          ...commandOptions,
          stdio: "ignore",
        });
      } catch (error) {
        child.kill();
        cleanupErrors.push(error);
      }
    }
    child.unref();
  }
  if (cleanupErrors.length) {
    const error = new AggregateError(
      cleanupErrors,
      "Could not clean up native preview smoke",
    );
    if (!failed) throw error;
    console.error(error);
  }
}
