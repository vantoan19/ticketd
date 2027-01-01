// Runs the quiet test app beside another command and writes one short report. See README.md.
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath, pathToFileURL } from "node:url";

import {
  PROVOCATIONS,
  buildReport,
  exitCode,
  parseArgs,
  refusal,
} from "./report.mjs";

export function compile() {
  const folder = mkdtempSync(join(tmpdir(), "ticketd-quiet-"));
  const exe = join(folder, "quiet.exe");
  execFileSync(
    join(
      process.env.SystemRoot,
      "Microsoft.NET/Framework64/v4.0.30319/csc.exe",
    ),
    [
      "/nologo",
      "/warnaserror",
      "/platform:x64",
      `/out:${exe}`,
      fileURLToPath(new URL("quiet.cs", import.meta.url)),
    ],
    { windowsHide: true, stdio: ["ignore", "inherit", "inherit"] },
  );
  return {
    exe,
    remove: () =>
      rmSync(folder, { recursive: true, force: true, maxRetries: 5 }),
  };
}

async function watch(exe, options) {
  const app = spawn(
    exe,
    options.watchOnly
      ? ["--watch-only", String(options.seconds)]
      : ["--run", String(options.seconds), "--i-am-a-test-computer"],
    { windowsHide: true, stdio: ["pipe", "pipe", "inherit"] },
  );
  // The app may end first; writing to it then is not an error.
  app.stdin.on("error", () => {});
  const kill = () => app.kill();
  process.on("exit", kill);
  const closed = once(app, "close");
  const events = [];
  let ready;
  const started = new Promise((resolve) => (ready = resolve));
  createInterface({ input: app.stdout }).on("line", (line) => {
    const event = JSON.parse(line);
    events.push(event);
    if (event.kind === "ready") ready(true);
  });

  let command;
  if (await Promise.race([started, closed.then(() => false)])) {
    if (options.command.length) {
      const [file, ...args] = options.command;
      const child = spawn(file, args, { stdio: "inherit" });
      const code = await new Promise((resolve) => {
        child.on("error", (error) => {
          console.error(error.message);
          resolve(1);
        });
        child.on("close", resolve);
      });
      command = { code };
    }
    app.stdin.write("stop\n");
  }
  const [code] = await closed;
  process.off("exit", kill);

  const report = buildReport(events, { ...options, appPid: app.pid });
  if (command) report.command = command;
  if (code !== 0 || events.at(-1)?.kind !== "done")
    report.error = `The watching app ended early with code ${code}.`;
  return report;
}

// Each helper must show up in the report as its kind of disturbance.
async function selfTest(exe, options) {
  let failed = 0;
  for (const [what, kind] of Object.entries(PROVOCATIONS)) {
    const command = [exe, "--provoke", what, "--i-am-a-test-computer"];
    const report = await watch(exe, { ...options, seconds: 5, command });
    const caught =
      !report.error && report.command?.code === 0 && kind in report.counts;
    if (!caught) failed++;
    console.log(
      `${caught ? "caught" : "MISSED"} ${what}: ${JSON.stringify(report.counts)}`,
    );
  }
  return failed ? 1 : 0;
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  const refused = refusal(process.env, options);
  if (refused) throw new Error(refused);
  if (process.platform !== "win32")
    throw new Error("The quiet test runs on Windows only.");
  const { exe, remove } = compile();
  try {
    if (options.selfTest) return await selfTest(exe, options);
    const report = await watch(exe, options);
    const text = JSON.stringify(report, null, 2) + "\n";
    if (options.report) writeFileSync(options.report, text);
    else process.stdout.write(text);
    return exitCode(report);
  } finally {
    remove();
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  main().then(
    (code) => (process.exitCode = code),
    (error) => {
      console.error(error.message);
      process.exitCode = 1;
    },
  );
}
