// Scene: design — opens a Design of 111 screens on its canvas and moves around it.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

import {
  buildIsolatedEnv,
  copyRunWorkspace,
  sampleProcessUsage,
  sleep,
  startApp,
} from "./app.mjs";
import { quantile } from "./goals.mjs";

const TITLE = "Speed scene screens";
const SIZES = [
  [390, 844],
  [1280, 800],
  [834, 1112],
];

/** Writes the Design's Files and returns the arguments that save it. */
export function designArguments(folder, count = 111) {
  fs.mkdirSync(folder, { recursive: true });
  const screens = [];
  const members = [];
  for (let n = 1; n <= count; n += 1) {
    const [width, height] = SIZES[n % SIZES.length];
    const file = `page-${n}.html`;
    fs.writeFileSync(
      path.join(folder, file),
      `<!doctype html><title>Screen ${n}</title><body style="font:24px sans-serif;background:hsl(${n * 37} 60% 92%)"><h1>Screen ${n}</h1>`,
    );
    screens.push({
      id: `s${n}`,
      title: `Screen ${n}`,
      file,
      size: { width, height },
    });
    members.push("--member", `page:${file}=${path.join(folder, file)}`);
  }
  const list = path.join(folder, "ticketd-design.json");
  fs.writeFileSync(list, JSON.stringify({ screens }));
  return [
    "artifact",
    "save",
    "--type",
    "design",
    "--title",
    TITLE,
    "--primary",
    "page-1.html",
    "--member",
    `list:ticketd-design.json=${list}`,
    ...members,
  ];
}

const nodesInView = `[...document.querySelectorAll('.react-flow__node')].filter((node) => {
  const box = node.getBoundingClientRect();
  return box.width > 2 && box.right > 0 && box.bottom > 0 && box.left < innerWidth && box.top < innerHeight;
})`;

const total = (usage) =>
  usage.processes.reduce((sum, p) => sum + (p.privateMB ?? 0), 0);

export async function runDesignScene({
  exe,
  cli,
  isolatedRoot,
  sourceWorkspace,
  runLabel,
}) {
  if (!cli)
    return { metrics: {}, detail: { skipped: "no CLI binary supplied" } };
  const { workspace, runDir } = copyRunWorkspace({
    isolatedRoot,
    runLabel: `design-${runLabel}`,
    sourceWorkspace,
  });
  const home = path.join(isolatedRoot, "home");
  fs.mkdirSync(home, { recursive: true });
  execFileSync(cli, designArguments(path.join(runDir, "screens")), {
    env: buildIsolatedEnv({
      root: isolatedRoot,
      workspace,
      home,
      webview: path.join(runDir, "webview"),
    }),
    stdio: "ignore",
  });
  const app = await startApp({ exe, isolatedRoot, workspace, agent: false });
  try {
    const { page } = app;
    await page.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await sleep(9000);
    const clickText = (text) =>
      page.evaluate((words) => {
        const found = [...document.querySelectorAll("button, a, main *")].find(
          (el) =>
            el.textContent.trim() === words && el.getBoundingClientRect().width,
        );
        if (!found) throw new Error(`nothing says ${words}`);
        (found.closest("button, a") ?? found).click();
      }, text);
    await clickText("Artifacts");
    await sleep(3000);
    const before = total(sampleProcessUsage(app));
    const opened = page.evaluate(
      (inView, words) =>
        new Promise((resolve) => {
          const card = [...document.querySelectorAll("main *")].find(
            (el) => !el.childElementCount && el.textContent.trim() === words,
          );
          const started = performance.now();
          const seen = { framesMs: null, picturesMs: null };
          (card.closest("button, a") ?? card).click();
          const look = () => {
            const at = performance.now() - started;
            const nodes = new Function(`return ${inView}`)();
            if (nodes.length > 5) {
              seen.framesMs ??= at;
              if (nodes.every((n) => n.querySelector("img")?.naturalWidth))
                seen.picturesMs = at;
            }
            if (seen.picturesMs !== null || at > 45000) resolve(seen);
            else requestAnimationFrame(look);
          };
          requestAnimationFrame(look);
        }),
      nodesInView,
      TITLE,
    );
    const { framesMs, picturesMs } = await opened;
    await sleep(2000);
    await page.evaluate(() => {
      const gaps = (window.__designGaps = []);
      let last;
      const tick = (at) => {
        if (last !== undefined) gaps.push(at - last);
        last = at;
        if (window.__designGaps === gaps) requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });
    const wheel = async (deltaX, deltaY, modifiers, times) => {
      for (let i = 0; i < times; i += 1) {
        await page.send("Input.dispatchMouseEvent", {
          type: "mouseWheel",
          x: 700,
          y: 400,
          deltaX,
          deltaY,
          modifiers,
        });
        await sleep(16);
      }
    };
    await wheel(0, 16, 0, 90);
    await wheel(15, 0, 0, 80);
    await wheel(0, -1.3, 2, 70);
    await wheel(0, 1.5, 2, 90);
    const gaps = await page.evaluate(() => {
      const seen = window.__designGaps;
      window.__designGaps = null;
      return seen;
    });
    await sleep(3000);
    const memoryMb = total(sampleProcessUsage(app)) - before;
    return {
      metrics: {
        design_frames_ms: +(framesMs ?? NaN).toFixed(0),
        design_pictures_ms: +(picturesMs ?? NaN).toFixed(0),
        design_frame_p95_ms: +quantile(gaps, 0.95).toFixed(1),
        design_memory_mb: +memoryMb.toFixed(0),
      },
      detail: { frames: gaps.length },
    };
  } finally {
    await app.stop();
    fs.rmSync(runDir, { recursive: true, force: true });
  }
}
