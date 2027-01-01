// Compiles the app and runs only the parts that can't disturb anyone. Not on everyday computers: a fresh
// program with keyboard hooks in a temporary folder can alarm their security software.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { after, before, describe, test } from "node:test";
import { fileURLToPath } from "node:url";

import { compile } from "./quiet.mjs";

const entry = fileURLToPath(new URL("quiet.mjs", import.meta.url));
const skip =
  !(
    process.platform === "win32" &&
    process.env.TICKETD_QUIET_TEST_COMPUTER === "1"
  ) && "needs a Windows test computer";

describe("the Windows app", { skip }, () => {
  let app;
  const env = { ...process.env };
  delete env.TICKETD_QUIET_TEST_COMPUTER;
  const run = (file, args) =>
    spawnSync(file, args, { env, encoding: "utf8", windowsHide: true });
  before(() => (app = compile()));
  after(() => app?.remove());

  test("decides correctly", () => {
    const out = execFileSync(app.exe, ["--self-check"], {
      encoding: "utf8",
      windowsHide: true,
    });
    assert.match(out, /"done"/);
  });

  // Neither the variable nor the flag is given, so two checks stand between this and the desktop.
  test("refuses to start and says why", () => {
    for (const [file, args] of [
      [app.exe, []],
      [process.execPath, [entry]],
    ]) {
      const result = run(file, args);
      assert.notEqual(result.status, 0);
      assert.match(result.stderr, /Refused: .*test computer/);
    }
  });

  test("watches without touching anything", () => {
    const result = run(process.execPath, [
      entry,
      "--watch-only",
      "--seconds",
      "2",
    ]);
    const report = JSON.parse(result.stdout);
    assert.equal(report.error, undefined, result.stderr);
    assert.match(report.notSeen.join("\n"), /--watch-only/);
    assert.equal(report.counts.keys, undefined);
  });
});
