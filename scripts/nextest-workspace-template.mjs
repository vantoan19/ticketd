#!/usr/bin/env node
// cargo-nextest setup script: allocates a unique per-run path for TICKETD_TEST_TEMPLATE_DB and
// exports it via $NEXTEST_ENV. The first test process builds the empty Workspace from
// format::LADDER into that file once; every other process in the run clones it.
import { randomUUID } from "node:crypto";
import {
  appendFileSync,
  mkdirSync,
  readdirSync,
  rmSync,
  statSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const STALE_MS = 2 * 60 * 60 * 1000;

export function allocateTemplatePath({
  env = process.env,
  now = Date.now(),
  baseDir,
} = {}) {
  const root = path.join(
    baseDir ?? env.RUNNER_TEMP ?? tmpdir(),
    "ticketd-test-templates",
  );
  mkdirSync(root, { recursive: true });
  pruneStaleEntries(root, now);
  return path.join(root, `empty-workspace-${now}-${randomUUID()}.sqlite3`);
}

function pruneStaleEntries(root, now) {
  let entries;
  try {
    entries = readdirSync(root);
  } catch {
    return;
  }
  for (const name of entries) {
    const full = path.join(root, name);
    try {
      if (now - statSync(full).mtimeMs > STALE_MS) {
        rmSync(full, { force: true });
      }
    } catch {
      // Another process may have deleted or renamed the file.
    }
  }
}

export function run(env = process.env) {
  const nextestEnv = env.NEXTEST_ENV;
  if (!nextestEnv) {
    throw new Error(
      "NEXTEST_ENV is not set; run this script through cargo-nextest",
    );
  }
  const templatePath = allocateTemplatePath({ env });
  appendFileSync(nextestEnv, `TICKETD_TEST_TEMPLATE_DB=${templatePath}\n`);
  return templatePath;
}

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))
) {
  run();
}
