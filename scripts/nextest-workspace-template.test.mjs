import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { allocateTemplatePath, run } from "./nextest-workspace-template.mjs";

const scriptPath = fileURLToPath(
  new URL("./nextest-workspace-template.mjs", import.meta.url),
);

test("writes a unique TICKETD_TEST_TEMPLATE_DB entry to NEXTEST_ENV", () => {
  const dir = mkdtempSync(path.join(tmpdir(), "template-script-test-"));
  const nextestEnv = path.join(dir, "nextest.env");
  writeFileSync(nextestEnv, "EXISTING=1\n");

  const first = run({ NEXTEST_ENV: nextestEnv, RUNNER_TEMP: dir });
  const second = run({ NEXTEST_ENV: nextestEnv, RUNNER_TEMP: dir });
  assert.notEqual(first, second);
  assert.ok(first.startsWith(path.join(dir, "ticketd-test-templates")));
  assert.ok(first.endsWith(".sqlite3"));

  const lines = readFileSync(nextestEnv, "utf8").trim().split("\n");
  assert.deepEqual(lines, [
    "EXISTING=1",
    `TICKETD_TEST_TEMPLATE_DB=${first}`,
    `TICKETD_TEST_TEMPLATE_DB=${second}`,
  ]);
});

test("prunes template files older than two hours while keeping recent ones", () => {
  const dir = mkdtempSync(path.join(tmpdir(), "template-prune-test-"));
  const first = allocateTemplatePath({ baseDir: dir, now: 10_000_000_000 });
  const folder = path.dirname(first);
  const stale = path.join(folder, "stale.sqlite3");
  const fresh = path.join(folder, "fresh.sqlite3");
  writeFileSync(stale, "old");
  writeFileSync(fresh, "new");

  const now = 10_000_000_000;
  utimesSync(
    stale,
    (now - 3 * 60 * 60 * 1000) / 1000,
    (now - 3 * 60 * 60 * 1000) / 1000,
  );
  utimesSync(
    fresh,
    (now - 10 * 60 * 1000) / 1000,
    (now - 10 * 60 * 1000) / 1000,
  );

  allocateTemplatePath({ baseDir: dir, now });
  assert.equal(existsSync(stale), false);
  assert.equal(existsSync(fresh), true);
});

test("CLI entry point writes NEXTEST_ENV and fails clearly when NEXTEST_ENV is missing", () => {
  const dir = mkdtempSync(path.join(tmpdir(), "template-cli-test-"));
  const nextestEnv = path.join(dir, "nextest.env");
  writeFileSync(nextestEnv, "");

  const ok = spawnSync(process.execPath, [scriptPath], {
    encoding: "utf8",
    env: { ...process.env, NEXTEST_ENV: nextestEnv, RUNNER_TEMP: dir },
  });
  assert.equal(ok.status, 0, ok.stderr);
  assert.match(
    readFileSync(nextestEnv, "utf8"),
    /^TICKETD_TEST_TEMPLATE_DB=.+\.sqlite3\n$/,
  );

  const envWithoutNextest = { ...process.env };
  delete envWithoutNextest.NEXTEST_ENV;
  const missing = spawnSync(process.execPath, [scriptPath], {
    encoding: "utf8",
    env: envWithoutNextest,
  });
  assert.notEqual(missing.status, 0);
  assert.match(missing.stderr, /NEXTEST_ENV/);
});
