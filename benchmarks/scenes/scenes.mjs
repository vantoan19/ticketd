// Speed scenes driven against an isolated perf-lab build of ticketd-desktop over CDP.
// Every target ID/name comes from the generated workspace manifest (zero hardcoded real IDs).
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";

import {
  buildIsolatedEnv,
  copyRunWorkspace,
  diffProcessUsage,
  recordIpcCommands,
  sampleProcessUsage,
  sleep,
  startApp,
} from "./app.mjs";
import { runDesignScene } from "./design-scene.mjs";
import { quantile } from "./goals.mjs";

export const ALL_SCENES = [
  "openchat",
  "working",
  "typing",
  "interact",
  "workflow-board",
  "saving-herd",
  "rpwaits",
  "launch",
  "syncspin",
  "idle",
  "cli",
  "design",
];

const invoke = (page, cmd, args = {}) =>
  page.evaluate(
    async (command, payload) => {
      const started = performance.now();
      try {
        const value = await window.__TAURI_INTERNALS__.invoke(command, payload);
        return { ms: +(performance.now() - started).toFixed(1), value };
      } catch (error) {
        return {
          ms: +(performance.now() - started).toFixed(1),
          error: typeof error === "string" ? error : JSON.stringify(error),
        };
      }
    },
    cmd,
    args,
  );

const dispatchClick = async (page, point) => {
  await page.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: point.x,
    y: point.y,
  });
  await page.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: point.x,
    y: point.y,
    button: "left",
    buttons: 1,
    clickCount: 1,
  });
  await page.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: point.x,
    y: point.y,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
  return point;
};

const clickElement = async (page, selector, startsWith = null, index = 0) => {
  const point = await page.evaluate(
    (sel, prefix, idx) => {
      const isVisible = (el) => {
        if (!el) return false;
        const r = el.getBoundingClientRect();
        return (
          r.width > 0 &&
          r.height > 0 &&
          el.checkVisibility({
            opacityProperty: false,
            visibilityProperty: true,
          })
        );
      };
      const label = (el) =>
        (el.getAttribute("aria-label") || el.innerText || "")
          .replace(/\s+/g, " ")
          .trim();
      const matches = [...document.querySelectorAll(sel)].filter(
        (el) => isVisible(el) && (!prefix || label(el).includes(prefix)),
      );
      const target = matches[idx];
      if (!target) return null;
      target.scrollIntoView({ block: "center" });
      const r = target.getBoundingClientRect();
      return {
        x: r.left + Math.min(r.width / 2, 120),
        y: r.top + r.height / 2,
      };
    },
    selector,
    startsWith,
    index,
  );
  if (!point) {
    throw new Error(`Element not found: ${selector} (${startsWith ?? "any"})`);
  }
  return dispatchClick(page, point);
};

const totalCores = (rows) =>
  rows.reduce(
    (sum, row) => sum + (Number.isFinite(row.cores) ? row.cores : 0),
    0,
  );

/**
 * Scene: openchat — opens the busiest Chat and runs the scripted agent for `seconds`.
 */
export async function runOpenChatScene({
  exe,
  isolatedRoot,
  sourceWorkspace,
  manifest,
  runLabel,
  seconds = 25,
  gapMs = 2000,
}) {
  const { workspace } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `openchat-${runLabel}`,
    sourceWorkspace,
  });
  const app = await startApp({ exe, isolatedRoot, workspace, agent: true });
  try {
    const { page } = app;
    await page.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const rec = await recordIpcCommands(page);
    await sleep(9000);

    await clickElement(page, "nav button", "Chats");
    await sleep(2500);
    rec.take();
    await clickElement(
      page,
      "li.chat-row-item button.ui-item",
      manifest.busiestChatTitle.slice(0, 24),
    );
    await sleep(4000);
    const openCmds = rec.take();
    const openMs = openCmds.find((c) => c.name === "chat_open")?.ms ?? NaN;

    const sent = await invoke(page, "chat_send", {
      chatId: manifest.busiestChatId,
      text: "Continue the work",
      queue: false,
    });
    if (sent.error) throw new Error(`chat_send failed: ${sent.error}`);
    await sleep(1500);
    rec.take();

    const before = sampleProcessUsage(app);
    const work = invoke(page, "perf_agent", {
      turn: 1,
      steps: Math.max(1, Math.round((seconds * 1000) / gapMs)),
      gapMs,
      input: 1400,
      output: 6600,
      end: false,
    });
    await sleep(seconds * 1000);
    const after = sampleProcessUsage(app);
    await work;

    const diff = diffProcessUsage(before, after);
    const appRow = diff.find((r) => r.role === "app");
    return {
      metrics: {
        openchat_cores: +totalCores(diff).toFixed(3),
        openchat_read_mbs: appRow?.readMBs ?? NaN,
        openchat_open_ms: Number.isFinite(openMs) ? +openMs.toFixed(1) : NaN,
      },
      detail: { diff },
    };
  } finally {
    await app.stop();
  }
}

/**
 * Scene: working — one agent works in the busiest Chat while the window stays on Tickets.
 */
export async function runWorkingScene({
  exe,
  isolatedRoot,
  sourceWorkspace,
  manifest,
  runLabel,
  seconds = 30,
  gapMs = 2000,
}) {
  const { workspace } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `working-${runLabel}`,
    sourceWorkspace,
  });
  const app = await startApp({ exe, isolatedRoot, workspace, agent: true });
  try {
    const { page } = app;
    await page.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const rec = await recordIpcCommands(page);
    await sleep(10000);

    const sent = await invoke(page, "chat_send", {
      chatId: manifest.busiestChatId,
      text: "Continue the work",
      queue: false,
    });
    if (sent.error) throw new Error(`chat_send failed: ${sent.error}`);
    await sleep(500);
    rec.take();

    const before = sampleProcessUsage(app);
    const work = invoke(page, "perf_agent", {
      turn: 1,
      steps: Math.max(1, Math.round((seconds * 1000) / gapMs)),
      gapMs,
      input: 1400,
      output: 6600,
      end: false,
    });
    await sleep(seconds * 1000);
    const after = sampleProcessUsage(app);
    await work;

    const diff = diffProcessUsage(before, after);
    const overview = await invoke(page, "chat_overview");
    return {
      metrics: {
        working_cores: +totalCores(diff).toFixed(3),
        working_label_ms: overview.ms,
      },
      detail: { diff, overviewMs: overview.ms },
    };
  } finally {
    await app.stop();
  }
}

/**
 * Scene: typing — measures keystroke-to-paint latency in the busiest Chat while its agent works.
 */
export async function runTypingScene({
  exe,
  isolatedRoot,
  sourceWorkspace,
  manifest,
  runLabel,
  seconds = 20,
}) {
  const { workspace } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `typing-${runLabel}`,
    sourceWorkspace,
  });
  const app = await startApp({ exe, isolatedRoot, workspace, agent: true });
  try {
    const { page } = app;
    await page.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await sleep(5000);
    await clickElement(page, "nav button", "Chats");
    await sleep(1500);
    await clickElement(
      page,
      "li.chat-row-item button.ui-item",
      manifest.busiestChatTitle.slice(0, 24),
    );
    await sleep(3500);

    await page.evaluate(() => {
      window.__typed = [];
      addEventListener(
        "keydown",
        (event) => {
          const at = event.timeStamp;
          requestAnimationFrame(() => {
            const channel = new MessageChannel();
            channel.port1.onmessage = () =>
              window.__typed.push(performance.now() - at);
            channel.port2.postMessage(0);
          });
        },
        { capture: true },
      );
    });

    const typeFor = async (durationMs) => {
      await page.evaluate(() => {
        window.__typed.length = 0;
      });
      const letters = "the quick brown fox jumps over the lazy dog ";
      const until = Date.now() + durationMs;
      for (let i = 0; Date.now() < until; i += 1) {
        const ch = letters[i % letters.length];
        const next = Date.now() + 130;
        await page.send("Input.dispatchKeyEvent", {
          type: "keyDown",
          key: ch,
          text: ch,
          unmodifiedText: ch,
        });
        await page.send("Input.dispatchKeyEvent", { type: "keyUp", key: ch });
        await sleep(Math.max(0, next - Date.now()));
      }
      await sleep(300);
      return page.evaluate(() => [...window.__typed]);
    };

    await clickElement(page, "textarea, [contenteditable=true]");
    await sleep(300);
    const quiet = await typeFor(6000);

    const sent = await invoke(page, "chat_send", {
      chatId: manifest.busiestChatId,
      text: "Continue the work",
      queue: false,
    });
    if (sent.error) throw new Error(`chat_send failed: ${sent.error}`);
    await sleep(1500);

    const work = invoke(page, "perf_agent", {
      turn: 1,
      steps: Math.max(1, Math.round(seconds / 2)),
      gapMs: 2000,
      input: 1400,
      output: 6600,
      end: false,
    });
    const busy = await typeFor(seconds * 1000);
    await work;

    return {
      metrics: {
        typing_p95_ms: +quantile(busy, 0.95).toFixed(1),
      },
      detail: {
        quietP50: +quantile(quiet, 0.5).toFixed(1),
        quietP95: +quantile(quiet, 0.95).toFixed(1),
        busyP50: +quantile(busy, 0.5).toFixed(1),
        busyP95: +quantile(busy, 0.95).toFixed(1),
        busyMax: +Math.max(0, ...busy).toFixed(1),
      },
    };
  } finally {
    await app.stop();
  }
}

/**
 * Scene: interact — page switches (first visit and return), opening a Ticket/Chat/Plan,
 * arrow navigation, search, and Chat typing.
 */
export async function runInteractScene({
  exe,
  isolatedRoot,
  sourceWorkspace,
  manifest,
  runLabel,
  passes = 5,
}) {
  const { workspace } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `interact-${runLabel}`,
    sourceWorkspace,
  });
  const app = await startApp({ exe, isolatedRoot, workspace, agent: true });
  try {
    const { page } = app;
    await page.send("Performance.enable");
    await page.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await sleep(9000);

    await page.evaluate(() => {
      const vis = (el) => {
        if (!el) return false;
        const r = el.getBoundingClientRect();
        return (
          r.width > 0 &&
          r.height > 0 &&
          r.bottom > 0 &&
          r.top < innerHeight &&
          el.checkVisibility({
            opacityProperty: false,
            visibilityProperty: true,
          })
        );
      };
      const text = (el) =>
        (el.getAttribute("aria-label") || el.innerText || "")
          .replace(/\s+/g, " ")
          .trim();
      const some = (sel, predicate = () => true) =>
        [...document.querySelectorAll(sel)].find(
          (el) => vis(el) && predicate(el),
        );
      const after = (then) => {
        const ch = new MessageChannel();
        ch.port1.onmessage = () => then(performance.now());
        ch.port2.postMessage(0);
      };
      const painted = (then) => requestAnimationFrame(() => after(then));
      const L = (window.__lab = { vis, text, some, run: null });
      L.arm = (type, readyExpr) => {
        const run = (L.run = { input: null, first: null, ready: null });
        const check = new Function("L", `return (${readyExpr})`);
        addEventListener(
          type,
          (event) => {
            run.input = event.timeStamp;
            painted((t) => {
              run.first = t;
            });
            const poll = () => {
              let ok = false;
              try {
                ok = Boolean(check(L));
              } catch {
                // Ignore transient DOM state while switching pages.
              }
              if (ok) after((t) => (run.ready = t));
              else if (performance.now() - run.input < 15000) {
                requestAnimationFrame(poll);
              }
            };
            requestAnimationFrame(poll);
          },
          { capture: true, once: true },
        );
      };
      L.point = (sel, starts, index = 0) => {
        const matches = [...document.querySelectorAll(sel)].filter(
          (el) => vis(el) && (!starts || text(el).startsWith(starts)),
        );
        const el = matches[index];
        if (!el) return null;
        el.scrollIntoView({ block: "nearest" });
        const r = el.getBoundingClientRect();
        return {
          x: r.left + Math.min(r.width / 2, 120),
          y: r.top + r.height / 2,
          id: el.dataset.ticketReference ?? text(el).slice(0, 40),
        };
      };
    });

    const rows = new Map();
    const act = async (name, type, perform, readyExpr, settleMs = 1100) => {
      await page.evaluate(
        (t, expr) => window.__lab.arm(t, expr),
        type,
        readyExpr,
      );
      await perform();
      let result;
      const until = Date.now() + 16000;
      do {
        await sleep(60);
        result = await page.evaluate(() => window.__lab.run);
      } while (result.ready === null && Date.now() < until);
      await sleep(settleMs);
      result = await page.evaluate(() => window.__lab.run);
      const readyMs =
        result.ready === null ? NaN : +(result.ready - result.input).toFixed(1);
      if (!rows.has(name)) rows.set(name, []);
      rows.get(name).push(readyMs);
    };

    const clickPoint =
      (sel, starts = null, index = 0) =>
      async () => {
        const p = await page.evaluate(
          (s, prefix, idx) => window.__lab.point(s, prefix, idx),
          sel,
          starts,
          index,
        );
        if (!p) throw new Error(`Nothing to click: ${sel} ${starts ?? ""}`);
        return dispatchClick(page, p);
      };

    const planPrefix = manifest.featuredPlanName.slice(0, 12);
    const go = (name, starts, readyExpr) =>
      act(name, "click", clickPoint("nav button", starts), readyExpr);

    for (let i = 0; i < passes; i += 1) {
      const suffix = i === 0 ? " (first)" : "";
      await go(
        "Documents" + suffix,
        "Documents",
        `L.some("button.document-list-open")`,
      );
      await go(
        "Tickets" + suffix,
        "All tickets",
        `L.some("button.ticket-row")`,
      );
      const ref = await page.evaluate(
        (idx) => window.__lab.point("button.ticket-row", null, idx)?.id,
        2 + i,
      );
      await act(
        "Open a Ticket" + suffix,
        "click",
        clickPoint("button.ticket-row", null, 2 + i),
        `L.some(".detail-reference", (e) => e.innerText.includes(${JSON.stringify(ref)}))`,
      );
      await go(
        "Plan overview" + suffix,
        planPrefix,
        `L.some(".plan-overview-title", (e) => e.innerText.startsWith(${JSON.stringify(planPrefix)})) && L.some(".plan-overview-row-open")`,
      );
      await go("Chats" + suffix, "Chats", `L.some("li.chat-row-item")`);
      await act(
        "Open a Chat" + suffix,
        "click",
        clickPoint("li.chat-row-item button.ui-item", null, i % 2 ? 1 : 3),
        `L.some(".chat-foldline, .chat-part, .chat-steps")`,
        1400,
      );
      await go(
        "Files" + suffix,
        "Files",
        `L.some("button.attachment-mrow-main")`,
      );
      await go(
        "Inbox" + suffix,
        "Inbox",
        `L.some("main h1", (e) => /Inbox/.test(e.innerText))`,
      );
    }

    await sleep(1000);
    const usage = sampleProcessUsage(app);
    const renderer = usage.processes.find((p) => p.role === "renderer");

    const firstVisits = [];
    const returnVisits = [];
    const breakdown = {};
    for (const [name, samples] of rows) {
      const med = quantile(samples, 0.5);
      breakdown[name] = +med.toFixed(1);
      if (name.endsWith("(first)")) firstVisits.push(med);
      else returnVisits.push(med);
    }

    return {
      metrics: {
        page_first_max_ms: firstVisits.length
          ? +Math.max(...firstVisits).toFixed(1)
          : NaN,
        page_return_max_ms: returnVisits.length
          ? +Math.max(...returnVisits).toFixed(1)
          : NaN,
        interact_renderer_private_mb: Number.isFinite(renderer?.privateMB)
          ? Math.round(renderer.privateMB)
          : NaN,
      },
      detail: {
        breakdown,
        rendererPrivateMB: Number.isFinite(renderer?.privateMB)
          ? Math.round(renderer.privateMB)
          : NaN,
      },
    };
  } finally {
    await app.stop();
  }
}

/**
 * Counts unique completed scripted-agent steps delivered over a `chat_open` channel.
 */
export function countDeliveredPerfSteps(records) {
  const completed = new Set();
  const visit = (entry) => {
    if (!entry) return;
    if (Array.isArray(entry)) {
      for (const child of entry) visit(child);
      return;
    }
    if (typeof entry !== "object") return;
    const unwrapped = entry.msg ?? entry;
    if (!unwrapped || typeof unwrapped !== "object") return;
    const item = unwrapped.kind === "item" ? unwrapped.item : unwrapped;
    if (!item || typeof item !== "object") return;
    if (item.kind === "steps" && Array.isArray(item.steps)) {
      for (const step of item.steps) {
        if (step?.state !== "done") continue;
        const text = `${step.command ?? ""} ${step.target ?? ""}`;
        const match = /\becho (\d+) synthetic payload\b/.exec(text);
        if (match) completed.add(`step-${match[1]}`);
      }
      return;
    }
    if (
      typeof item.id === "string" &&
      item.id.includes("perf-1-") &&
      item.state === "done"
    ) {
      completed.add(item.id);
    }
  };
  for (const record of records ?? []) {
    visit(record);
  }
  return completed.size;
}

/**
 * Scene: saving-herd — opens 55 other Chats first, then runs scripted agent steps in the
 * busiest Chat and reads `apply_chat_observations` save times from the isolated app log.
 */
export async function runSavingHerdScene({
  exe,
  isolatedRoot,
  sourceWorkspace,
  manifest,
  runLabel,
  otherChats = 55,
  steps = 12,
  gapMs = 1000,
}) {
  const { workspace } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `saving-herd-${runLabel}`,
    sourceWorkspace,
  });
  const app = await startApp({
    exe,
    isolatedRoot,
    workspace,
    agent: true,
    extraEnv: { TICKETD_LOG: "info,ticketd_chat_host=debug" },
  });
  try {
    const { page } = app;
    await sleep(6000);

    const ids = [];
    for (const scope of ["active", "archived", "trashed"]) {
      const list = (await invoke(page, "chat_list", { scope })).value ?? [];
      for (const chat of list) {
        if (chat.id !== manifest.busiestChatId) ids.push(chat.id);
      }
    }
    ids.length = Math.min(ids.length, otherChats);

    for (const id of [manifest.busiestChatId, ...ids]) {
      await page.evaluate(async (chatId) => {
        const T = window.__TAURI_INTERNALS__;
        const opened = await T.invoke("chat_open", {
          chatId,
          historyStart: null,
          changes: `__CHANNEL__:${T.transformCallback(() => {})}`,
        });
        await T.invoke("chat_close", { subscription: opened.subscription });
      }, id);
    }

    await page.evaluate(async (chatId) => {
      const T = window.__TAURI_INTERNALS__;
      window.__herdGot = [];
      await T.invoke("chat_open", {
        chatId,
        historyStart: null,
        changes: `__CHANNEL__:${T.transformCallback((msg) => window.__herdGot.push({ at: Date.now(), msg: msg?.message ?? msg }))}`,
      });
    }, manifest.busiestChatId);

    const sent = await invoke(page, "chat_send", {
      chatId: manifest.busiestChatId,
      text: "Continue the work",
      queue: false,
    });
    if (sent.error) throw new Error(`chat_send failed: ${sent.error}`);
    await sleep(1200);

    let begun = Date.now();
    let done = null;
    for (let attempt = 0; attempt < 25; attempt += 1) {
      begun = Date.now();
      done = await invoke(page, "perf_agent", {
        turn: 1,
        steps,
        gapMs,
        input: 1400,
        output: 6600,
        end: false,
      });
      if (!/no live session/.test(done.error ?? "")) break;
      await sleep(250);
    }
    if (done?.error) throw new Error(`perf_agent failed: ${done.error}`);
    await sleep(2500);

    const rawMessages = await page.evaluate(() =>
      (window.__herdGot ?? []).map((record) => record?.msg),
    );
    const delivered = countDeliveredPerfSteps(rawMessages);

    const logFiles = fs
      .globSync("**/logs/ticketd.*log", { cwd: app.home })
      .map((f) => path.join(app.home, f));
    const parseDurationMs = (raw) => {
      const m = /^([\d.]+)(ns|µs|us|ms|s)$/.exec(raw ?? "");
      if (!m) return NaN;
      const factor = { ns: 1e-6, µs: 1e-3, us: 1e-3, ms: 1, s: 1000 }[m[2]];
      return Number(m[1]) * factor;
    };
    const saves = [];
    for (const file of logFiles) {
      for (const line of fs.readFileSync(file, "utf8").split("\n")) {
        if (!line.trim()) continue;
        try {
          const entry = JSON.parse(line);
          if (
            entry.message === "close" &&
            entry.span?.name === "apply_chat_observations" &&
            Date.parse(entry.timestamp) >= begun
          ) {
            const busy = parseDurationMs(entry["time.busy"]) || 0;
            const idle = parseDurationMs(entry["time.idle"]) || 0;
            saves.push(busy + idle);
          }
        } catch {
          // Skip non-JSON lines.
        }
      }
    }

    return {
      metrics: {
        saving_herd_p50_ms: saves.length
          ? +quantile(saves, 0.5).toFixed(1)
          : NaN,
        saving_herd_delivered: delivered,
        saving_herd_expected: steps,
      },
      detail: {
        otherChatsOpened: ids.length,
        saves: saves.length,
        delivered,
        expected: steps,
        p50Ms: +quantile(saves, 0.5).toFixed(1),
        p95Ms: +quantile(saves, 0.95).toFixed(1),
        maxMs: saves.length ? +Math.max(...saves).toFixed(1) : NaN,
      },
    };
  } finally {
    await app.stop();
  }
}

/**
 * Scene: rpwaits — launches on a hard-linked attachments copy so today's daily restore point
 * runs, and measures ticket/Document/Files/CLI waits throughout.
 */
export async function runRestorePointWaitsScene({
  exe,
  cli,
  isolatedRoot,
  sourceWorkspace,
  manifest,
  runLabel,
  limitSeconds = 600,
}) {
  const { workspace } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `rpwaits-${runLabel}`,
    sourceWorkspace,
    hardLinkAttachments: true,
  });

  const db = new DatabaseSync(workspace, { readOnly: true });
  const doc = db
    .prepare(
      "SELECT id, body FROM documents WHERE trashed = 0 AND length(body) > 200 ORDER BY id LIMIT 1",
    )
    .get();
  db.close();
  if (!doc) throw new Error("No document found in generated workspace");

  const app = await startApp({ exe, isolatedRoot, workspace, agent: true });
  const cliEnv = buildIsolatedEnv({
    root: isolatedRoot,
    workspace,
    home: app.home,
    webview: path.join(app.runDir, "webview"),
  });

  const runCli = (...args) =>
    new Promise((resolve) => {
      const started = performance.now();
      let stderr = "";
      const child = spawn(cli, args, { env: cliEnv });
      child.stderr.on("data", (chunk) => (stderr += chunk));
      child.on("close", (code) =>
        resolve({
          ms: performance.now() - started,
          error: code ? stderr.trim().slice(0, 160) : undefined,
        }),
      );
    });

  try {
    const { page } = app;
    for (let i = 0; i < 60; i += 1) {
      const ready = await page.evaluate(() =>
        Boolean(
          window.__TAURI_INTERNALS__?.invoke &&
          document.querySelector("nav button"),
        ),
      );
      if (ready) break;
      await sleep(500);
    }

    const status = async () =>
      page.evaluate(async () => {
        const s = await window.__TAURI_INTERNALS__.invoke(
          "daily_restore_point_status",
        );
        return { running: Boolean(s?.running), failure: s?.failure ?? null };
      });

    for (let i = 0; i < 600; i += 1) {
      if ((await status()).running) break;
      await sleep(100);
    }

    const began = Date.now();
    let active = true;
    let seq = 0;
    const ops = {
      ticketSave: () =>
        invoke(page, "change_ticket", {
          reference: manifest.featuredTicketRef,
          patch: { status: ++seq % 2 ? "In progress" : "Todo" },
          requestId: crypto.randomUUID(),
        }),
      documentSave: () =>
        invoke(page, "save_document", {
          id: doc.id,
          title: null,
          body: `${doc.body}\n<!-- rp-${++seq} -->`,
          titleChanged: false,
          expectedUpdatedAt: null,
          requestId: crypto.randomUUID(),
          summary: null,
        }),
      filesBrowse: () =>
        invoke(page, "browse_attachments", {
          fileType: "all",
          sort: "added",
          quarantined: false,
          limit: 50,
          offset: 0,
        }),
      ...(cli
        ? {
            cliUpdate: () =>
              runCli(
                "activity",
                "add",
                manifest.featuredTicketRef,
                "--brief",
                `Restore-point check ${++seq}`,
                "--agent",
                "perf",
              ),
          }
        : {}),
    };

    const loops = Object.entries(ops).map(async ([name, call]) => {
      const waits = [];
      let failures = 0;
      while (active) {
        const result = await call();
        waits.push(result.ms);
        if (result.error) failures += 1;
        await sleep(250);
      }
      return [
        name,
        {
          maxMs: waits.length ? Math.max(...waits) : NaN,
          p50Ms: quantile(waits, 0.5),
          count: waits.length,
          failures,
        },
      ];
    });

    while (Date.now() - began < limitSeconds * 1000) {
      if (!(await status()).running) break;
      await sleep(250);
    }
    active = false;
    const results = Object.fromEntries(await Promise.all(loops));

    const totalFailures = Object.values(results).reduce(
      (sum, op) => sum + (op?.failures ?? 0),
      0,
    );

    return {
      metrics: {
        rpwaits_ticket_max_s: Number.isFinite(results.ticketSave?.maxMs)
          ? +(results.ticketSave.maxMs / 1000).toFixed(2)
          : NaN,
        rpwaits_files_max_s: Number.isFinite(results.filesBrowse?.maxMs)
          ? +(results.filesBrowse.maxMs / 1000).toFixed(2)
          : NaN,
        rpwaits_failures: totalFailures,
      },
      detail: {
        restorePointSeconds: +((Date.now() - began) / 1000).toFixed(1),
        operations: results,
      },
    };
  } finally {
    await app.stop();
  }
}

/**
 * Scene: launch — cold start + warm starts reusing the isolated WebView profile.
 */
export async function runLaunchScene({
  exe,
  isolatedRoot,
  sourceWorkspace,
  runLabel,
  starts = 5,
}) {
  const { workspace, runDir } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `launch-${runLabel}`,
    sourceWorkspace,
  });
  const runs = [];
  try {
    for (let i = 0; i < starts; i += 1) {
      const app = await startApp({
        exe,
        isolatedRoot,
        workspace,
        agent: false,
        keepRun: true,
      });
      try {
        const { page } = app;
        // The ticket list can appear before the saved landing preference resolves.
        // Older comparison builds have no Today command and open on All tickets.
        const until = Date.now() + 20000;
        let ready = null;
        let destination;
        while (!ready && Date.now() < until) {
          const visible = await page
            .evaluate(() => {
              const shown = (selector) =>
                [...document.querySelectorAll(selector)].some(
                  (el) => el.getBoundingClientRect().height > 0,
                );
              return {
                today: shown('.today-list [aria-label="Add a to-do"]'),
                tickets: shown("button.ticket-row"),
                at: performance.timeOrigin + performance.now(),
              };
            })
            .catch(() => null);
          if (visible?.today || visible?.tickets) {
            if (!destination) {
              const { value, error } = await invoke(
                page,
                "today_planning_settings",
              );
              if (error && !/not found|unknown command/i.test(error))
                throw new Error(error);
              destination =
                value && value.start_on_today !== false
                  ? "Today"
                  : "All tickets";
            }
            if (destination === "Today" ? visible.today : visible.tickets)
              ready = visible;
          }
          if (!ready) await sleep(10);
        }
        if (!ready)
          throw new Error(
            `Launch timed out waiting for ${destination ?? "the first view"} after 20s`,
          );
        const settleUntil = Date.now() + 2500;
        let choiceAt = null;
        while (
          destination === "Today" &&
          !choiceAt &&
          Date.now() < settleUntil
        ) {
          choiceAt = await page.evaluate(() =>
            document
              .querySelector(
                '[aria-label="Available tickets"] [data-today-choice]',
              )
              ?.getBoundingClientRect().height
              ? performance.timeOrigin + performance.now()
              : null,
          );
          if (!choiceAt) await sleep(50);
        }
        await sleep(Math.max(0, settleUntil - Date.now()));
        const usage = sampleProcessUsage(app);
        const cpuSeconds = usage.processes.reduce((sum, p) => sum + p.cpu, 0);
        runs.push({
          rowsMs: ready.at - app.launched,
          destination,
          choiceMs: choiceAt ? choiceAt - app.launched : null,
          cpuSeconds,
        });
      } finally {
        await app.stop();
      }
    }
    const warm = runs.length > 1 ? runs.slice(1) : runs;
    return {
      metrics: {
        launch_cold_ms: runs[0]?.rowsMs ?? NaN,
        launch_choice_ms: +quantile(
          warm.map((r) => r.choiceMs).filter(Number.isFinite),
          0.5,
        ).toFixed(0),
        launch_rows_ms: +quantile(
          warm.map((r) => r.rowsMs),
          0.5,
        ).toFixed(0),
        launch_cpu_s: +quantile(
          warm.map((r) => r.cpuSeconds),
          0.5,
        ).toFixed(2),
      },
      detail: { runs },
    };
  } finally {
    fs.rmSync(runDir, { recursive: true, force: true });
  }
}

export const SYNC_SPIN_TARGET_SELECTOR =
  "[data-sync-status-trigger] > .sync-status-glyph, [data-sync-status-trigger] > svg";

/**
 * Scene: syncspin — measures renderer + GPU core cost of the turning sync icon.
 */
export async function runSyncSpinScene({
  exe,
  isolatedRoot,
  sourceWorkspace,
  runLabel,
  seconds = 6,
}) {
  const { workspace } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `syncspin-${runLabel}`,
    sourceWorkspace,
  });
  const app = await startApp({ exe, isolatedRoot, workspace, agent: false });
  try {
    const { page } = app;
    await page.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await sleep(9000);
    const spinInfo = await page.evaluate((selector) => {
      let target = document.querySelector(selector);
      if (!target) {
        const host =
          document.querySelector("nav")?.parentElement ?? document.body;
        const button = document.createElement("button");
        button.setAttribute("data-sync-status-trigger", "");
        button.innerHTML =
          '<span class="sync-status-glyph"><svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/></svg></span>';
        host.append(button);
        target = button.querySelector(".sync-status-glyph");
      }
      target.setAttribute("data-spinning", "");
      return {
        tag: target.tagName.toLowerCase(),
        className: target.getAttribute("class") ?? "",
        animationName: getComputedStyle(target).animationName,
      };
    }, SYNC_SPIN_TARGET_SELECTOR);
    if (!spinInfo.animationName || spinInfo.animationName === "none") {
      throw new Error(
        `syncspin target did not animate (tag=${spinInfo.tag}, class=${spinInfo.className}, animationName=${spinInfo.animationName})`,
      );
    }
    await sleep(700);
    const before = sampleProcessUsage(app);
    await sleep(seconds * 1000);
    const after = sampleProcessUsage(app);
    const diff = diffProcessUsage(before, after);
    const spinCores = diff
      .filter((r) => r.role === "renderer" || r.role === "gpu-process")
      .reduce((sum, r) => sum + r.cores, 0);
    return {
      metrics: {
        syncspin_cores: +spinCores.toFixed(3),
      },
      detail: { diff },
    };
  } finally {
    await app.stop();
  }
}

/**
 * Scene: idle — measures CPU cores and renderer memory with nothing running.
 */
export async function runIdleScene({
  exe,
  isolatedRoot,
  sourceWorkspace,
  runLabel,
  seconds = 25,
}) {
  const { workspace } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `idle-${runLabel}`,
    sourceWorkspace,
  });
  const app = await startApp({ exe, isolatedRoot, workspace, agent: true });
  try {
    const { page } = app;
    await page.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await sleep(27000);
    const before = sampleProcessUsage(app);
    await sleep(seconds * 1000);
    const after = sampleProcessUsage(app);
    const diff = diffProcessUsage(before, after);
    const renderer = diff.find((r) => r.role === "renderer");
    return {
      metrics: {
        idle_cores: +totalCores(diff).toFixed(4),
        idle_renderer_private_mb: renderer?.privateMB ?? NaN,
      },
      detail: { diff },
    };
  } finally {
    await app.stop();
  }
}

/**
 * Scene: cli — times representative CLI commands on the isolated generated workspace.
 */
export async function runCliScene({
  cli,
  isolatedRoot,
  sourceWorkspace,
  manifest,
  runLabel,
}) {
  if (!cli)
    return { metrics: {}, detail: { skipped: "no CLI binary supplied" } };
  const { workspace, runDir } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `cli-${runLabel}`,
    sourceWorkspace,
  });
  const home = path.join(isolatedRoot, "home");
  fs.mkdirSync(home, { recursive: true });
  const env = buildIsolatedEnv({
    root: isolatedRoot,
    workspace,
    home,
    webview: path.join(runDir, "webview"),
  });

  const timeOnce = (args) =>
    new Promise((resolve, reject) => {
      const started = performance.now();
      const child = spawn(cli, args, {
        env,
        stdio: ["ignore", "pipe", "pipe"],
      });
      let stderr = "";
      child.stderr.on("data", (d) => (stderr += d));
      child.on("close", (code) => {
        if (code !== 0)
          reject(new Error(`CLI ${args.join(" ")} failed: ${stderr}`));
        else resolve(performance.now() - started);
      });
    });

  try {
    const samples = [];
    const commands = [
      ["list"],
      ["show", manifest.featuredTicketRef],
      ["search", "telemetry"],
      ["plan", "list"],
      [
        "activity",
        "add",
        manifest.featuredTicketRef,
        "--brief",
        "CLI timing sample",
        "--agent",
        "perf",
      ],
    ];
    for (let round = 0; round < 4; round += 1) {
      for (const cmd of commands) {
        samples.push(await timeOnce(cmd));
      }
    }
    return {
      metrics: {
        cli_command_p95_ms: +quantile(samples, 0.95).toFixed(1),
      },
      detail: {
        count: samples.length,
        p50Ms: +quantile(samples, 0.5).toFixed(1),
        p95Ms: +quantile(samples, 0.95).toFixed(1),
      },
    };
  } finally {
    fs.rmSync(runDir, { recursive: true, force: true });
  }
}

export async function runWorkflowBoardScene({
  exe,
  isolatedRoot,
  sourceWorkspace,
  manifest,
  runLabel,
}) {
  if (!manifest.workflowBoard) {
    return {
      metrics: {},
      details: {
        skipped: "Requires a scale 7 Workspace with workflow storage",
      },
    };
  }
  const { workspace } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `workflow-board-${runLabel}`,
    sourceWorkspace,
  });
  const app = await startApp({ exe, isolatedRoot, workspace });
  try {
    const { page } = app;
    await page.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const allTickets = "nav button";
    const heading = "h1, h2";
    const board = '[aria-label="Ticket status board"]';
    const card = "[data-ticket-reference]";
    const firstStep = JSON.stringify(
      `${manifest.workflowBoard.firstStep} column`,
    );
    const filteredBoard = `${board} [aria-label=${firstStep}] ${card}`;
    const ready = async (selector, measure = false) => {
      const until = Date.now() + 15000;
      do {
        const elapsed = await page.evaluate(
          (target, timed) => {
            const visible = [...document.querySelectorAll(target)].some((el) =>
              el.checkVisibility({ visibilityProperty: true }),
            );
            if (!visible || (timed && !window.__boardClickAt)) return null;
            return timed ? performance.now() - window.__boardClickAt : 0;
          },
          selector,
          measure,
        );
        if (elapsed !== null) return +elapsed.toFixed(1);
        await sleep(16);
      } while (Date.now() < until);
      throw new Error(`Board scene timed out waiting for ${selector}`);
    };
    const open = async (selector, label, destination) => {
      await page.evaluate(() => {
        window.__boardClickAt = 0;
        addEventListener(
          "click",
          (event) => {
            window.__boardClickAt = event.timeStamp;
          },
          { capture: true, once: true },
        );
      });
      await clickElement(page, selector, label);
      return ready(destination, true);
    };

    await ready(allTickets);
    const listMs = await open(allTickets, "All tickets", "button.ticket-row");
    await clickElement(page, "[data-view-picker]", "Display: List");
    await ready('[aria-label="Display"] [role="radio"]');
    const boardMs = await open(
      '[aria-label="Display"] [role="radio"]',
      "Board",
      `${board} ${card}`,
    );

    if (
      await page.evaluate(() =>
        Boolean(
          document.querySelector('[aria-label="Display"][data-state="open"]'),
        ),
      )
    ) {
      await page.send("Input.dispatchKeyEvent", {
        type: "keyDown",
        key: "Escape",
        code: "Escape",
        windowsVirtualKeyCode: 27,
      });
      await page.send("Input.dispatchKeyEvent", {
        type: "keyUp",
        key: "Escape",
        code: "Escape",
        windowsVirtualKeyCode: 27,
      });
    }
    await clickElement(page, "[data-ticket-filters-trigger]");
    await ready('[data-filters-menu] [aria-haspopup="menu"]');
    await clickElement(
      page,
      '[data-filters-menu] [aria-haspopup="menu"]',
      "Type",
    );
    await ready('[aria-label="Type"] [role="menuitemcheckbox"]');
    await clickElement(
      page,
      '[aria-label="Type"] [role="menuitemcheckbox"]',
      manifest.workflowBoard.type,
    );
    const typeMs = await open(heading, "All tickets", filteredBoard);

    await clickElement(page, allTickets, "Chats");
    await ready("li.chat-row-item");
    const returnMs = await open(allTickets, "All tickets", filteredBoard);
    return {
      metrics: {
        workflow_board_first_max_ms: Math.max(listMs, boardMs, typeMs),
        workflow_board_return_ms: returnMs,
      },
      details: {
        listMs,
        boardMs,
        typeMs,
        returnMs,
        tickets: manifest.counts.tickets,
      },
    };
  } finally {
    await app.stop();
  }
}

export async function runSceneByName(scene, context) {
  switch (scene) {
    case "openchat":
      return runOpenChatScene(context);
    case "working":
      return runWorkingScene(context);
    case "typing":
      return runTypingScene(context);
    case "interact":
      return runInteractScene(context);
    case "workflow-board":
      return runWorkflowBoardScene(context);
    case "saving-herd":
      return runSavingHerdScene(context);
    case "rpwaits":
      return runRestorePointWaitsScene(context);
    case "launch":
      return runLaunchScene(context);
    case "syncspin":
      return runSyncSpinScene(context);
    case "idle":
      return runIdleScene(context);
    case "cli":
      return runCliScene(context);
    case "design":
      return runDesignScene(context);
    default:
      throw new Error(
        `Unknown scene "${scene}". Valid scenes: ${ALL_SCENES.join(", ")}`,
      );
  }
}
