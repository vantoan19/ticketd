import assert from "node:assert/strict";
import { mkdtempSync, rmSync, existsSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";

import {
  SPEC_GOALS,
  evaluateResults,
  renderComparisonTable,
} from "./goals.mjs";
import { evaluateHostLoad } from "./host-load.mjs";
import { buildIsolatedEnv, verifyIsolatedPath } from "./app.mjs";
import { generateWorkspace } from "./generate-workspace.mjs";

// Forbidden substrings from the private real/scrambled workspace that must NEVER appear.
const FORBIDDEN_REAL_MARKERS = [
  "35a9616f-cfb3-4fdf-a998-cfab70810b80",
  "Pvak",
  "td-perf-bin",
  "td-perf-keep",
  "vantoan",
];

test("goals: defines all eleven specification goals", () => {
  assert.equal(SPEC_GOALS.length, 11);
  for (const goal of SPEC_GOALS) {
    assert.ok(goal.id && goal.label && goal.unit);
    assert.equal(typeof goal.target, "number");
    assert.ok(goal.target > 0);
  }
});

test("goals: renders comparison table with medians, goals, and quiet verdict", () => {
  const summary = {
    aName: "main",
    bName: "branch",
    rounds: 3,
    scale: 1,
    hostLoad: evaluateHostLoad(
      [
        { phase: "before round 1", cores: 0.18 },
        { phase: "after round 1", cores: 0.22 },
      ],
      1.0,
    ),
    metrics: {
      typing_p95_ms: { a: [54, 52, 53], b: [14, 15, 16] },
      openchat_cores: { a: [2.6, 2.7, 2.5], b: [0.68, 0.7, 0.66] },
      idle_cores: { a: [0.02, 0.02, 0.02], b: [0.02, 0.02, 0.02] },
    },
  };
  const evaluated = evaluateResults(summary);
  assert.equal(evaluated.hostLoad.quiet, true);
  const table = renderComparisonTable(evaluated);
  assert.match(table, /main/);
  assert.match(table, /branch/);
  assert.match(table, /Goal/);
  assert.match(table, /50 ms/);
  assert.match(table, /Computer load: quiet/);
  assert.doesNotMatch(table, /TOO BUSY/);
});

test("goals: loudly flags when the computer was too busy for numbers to count", () => {
  const hostLoad = evaluateHostLoad(
    [
      { phase: "before round 1", cores: 0.25 },
      { phase: "after round 1", cores: 2.4 },
      { phase: "after round 2", cores: 0.3 },
    ],
    1.0,
  );
  assert.equal(hostLoad.quiet, false);
  assert.equal(hostLoad.peakCores, 2.4);
  assert.equal(hostLoad.noisySamples.length, 1);
  assert.match(hostLoad.warning, /too busy/i);

  const table = renderComparisonTable(
    evaluateResults({
      aName: "main",
      bName: "branch",
      rounds: 2,
      scale: 1,
      hostLoad,
      metrics: {
        idle_cores: { a: [0.02, 0.03], b: [0.02, 0.02] },
      },
    }),
  );
  assert.match(table, /TOO BUSY/i);
  assert.match(table, /do not count/i);
});

test("host-load: handles empty samples as unknown/unverified", () => {
  const result = evaluateHostLoad([], 1.0);
  assert.equal(result.quiet, false);
  assert.match(result.warning, /no host load samples/i);
});

test("isolation: verifyIsolatedPath rejects paths outside the run directory", () => {
  const root = mkdtempSync(path.join(tmpdir(), "ticketd-iso-test-"));
  try {
    const inside = path.join(root, "run-1", "workspace.sqlite3");
    assert.doesNotThrow(() => verifyIsolatedPath(inside, root, "workspace"));
    assert.throws(
      () =>
        verifyIsolatedPath(
          path.join(path.dirname(root), "other.sqlite3"),
          root,
          "workspace",
        ),
      /outside isolated root/i,
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("isolation: buildIsolatedEnv strips inherited TICKETD_* variables", () => {
  const root = mkdtempSync(path.join(tmpdir(), "ticketd-env-test-"));
  try {
    const ws = path.join(root, "ws", "workspace.sqlite3");
    const home = path.join(root, "home");
    const webview = path.join(root, "webview");
    const env = buildIsolatedEnv({
      baseEnv: {
        ...process.env,
        TICKETD_CHAT_ID: "real-chat-id",
        TICKETD_AUTOMATION_RUN_ID: "real-auto-id",
        TICKETD_TEST_WORKSPACE: "C:/real/workspace.sqlite3",
        TICKETD_PERF_HOME: "C:/real/home",
      },
      root,
      workspace: ws,
      home,
      webview,
      agent: true,
    });
    assert.equal(env.TICKETD_CHAT_ID, undefined);
    assert.equal(env.TICKETD_AUTOMATION_RUN_ID, undefined);
    assert.equal(env.TICKETD_TEST_WORKSPACE, path.resolve(ws));
    assert.equal(env.TICKETD_PERF_HOME, path.resolve(home));
    assert.equal(env.TICKETD_PERF_AGENT, "1");
    assert.equal(env.HOME, path.resolve(home));
    assert.equal(env.USERPROFILE, path.resolve(home));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("generator: produces deterministic, zero-real-data Workspace with valid foreign keys and scale support", async () => {
  const cli = process.env.TICKETD_BENCH_TEST_CLI;
  if (!cli) {
    // Allow running unit tests standalone when no CLI binary is passed; CI/verification passes TICKETD_BENCH_TEST_CLI.
    return;
  }
  const dir1 = mkdtempSync(path.join(tmpdir(), "ticketd-gen-s1-"));
  const dir2 = mkdtempSync(path.join(tmpdir(), "ticketd-gen-s2-"));
  try {
    // Use compact scale 0.05 for fast unit verification of determinism, ratios, FK integrity, and zero real markers.
    const m1 = await generateWorkspace({
      outDir: dir1,
      cliPath: cli,
      scale: 0.05,
      seed: 20261225,
      writeFiles: true,
    });
    const m2 = await generateWorkspace({
      outDir: dir2,
      cliPath: cli,
      scale: 0.05,
      seed: 20261225,
      writeFiles: false,
    });

    // Deterministic IDs across runs with identical seed.
    assert.equal(m1.busiestChatId, m2.busiestChatId);
    assert.equal(m1.featuredPlanName, m2.featuredPlanName);
    assert.equal(m1.counts.tickets, m2.counts.tickets);
    assert.equal(m1.counts.chats, m2.counts.chats);
    assert.equal(m1.counts.busiestChatSteps, m2.counts.busiestChatSteps);

    // Sub-agent steps must exceed 50% of the busiest Chat's steps.
    assert.ok(
      m1.counts.busiestChatSubAgentSteps > m1.counts.busiestChatSteps / 2,
      `expected >50% sub-agent steps, got ${m1.counts.busiestChatSubAgentSteps}/${m1.counts.busiestChatSteps}`,
    );
    assert.ok(m1.counts.quarantinedAttachments > 0);

    // Validate SQLite integrity & zero real markers.
    const db = new DatabaseSync(m1.workspacePath, { readOnly: true });
    try {
      const fk = db.prepare("PRAGMA foreign_key_check").all();
      assert.equal(
        fk.length,
        0,
        `foreign key errors: ${JSON.stringify(fk.slice(0, 5))}`,
      );

      const manifestText = readFileSync(
        path.join(dir1, "manifest.json"),
        "utf8",
      );
      for (const marker of FORBIDDEN_REAL_MARKERS) {
        assert.ok(
          !manifestText.includes(marker),
          `manifest contained forbidden marker: ${marker}`,
        );
      }

      // Check sample rows have no forbidden markers.
      const texts = [
        ...db.prepare("SELECT title AS t FROM tickets LIMIT 50").all(),
        ...db.prepare("SELECT name AS t FROM plans LIMIT 20").all(),
        ...db.prepare("SELECT title AS t FROM chats LIMIT 20").all(),
      ].map((r) => r.t);
      const joined = texts.join("\n");
      for (const marker of FORBIDDEN_REAL_MARKERS) {
        assert.ok(
          !joined.includes(marker),
          `database contained forbidden marker: ${marker}`,
        );
      }

      // Verify files were actually written on disk for dir1.
      const sampleAtt = db
        .prepare("SELECT locator FROM attachments LIMIT 5")
        .all();
      for (const row of sampleAtt) {
        const diskPath = path.join(
          `${m1.workspacePath}.attachments`,
          row.locator,
        );
        assert.ok(existsSync(diskPath), `missing attachment file ${diskPath}`);
      }
    } finally {
      db.close();
    }

    // Verify 3x scaling triples record counts and busiest-Chat length while preserving FK integrity.
    const dir3 = mkdtempSync(path.join(tmpdir(), "ticketd-gen-s3-"));
    try {
      const m3 = await generateWorkspace({
        outDir: dir3,
        cliPath: cli,
        scale: 0.15,
        seed: 20261225,
        writeFiles: false,
      });
      assert.equal(m3.counts.tickets, m1.counts.tickets * 3);
      assert.equal(m3.counts.documents, m1.counts.documents * 3);
      assert.equal(m3.counts.attachments, m1.counts.attachments * 3);
      assert.ok(
        Math.abs(m3.counts.busiestChatSteps - m1.counts.busiestChatSteps * 3) <=
          2,
        `expected ~3x busiestChatSteps, got ${m3.counts.busiestChatSteps} vs 3*${m1.counts.busiestChatSteps}`,
      );
      assert.ok(
        m3.counts.busiestChatSubAgentSteps > m3.counts.busiestChatSteps / 2,
      );
      const db3 = new DatabaseSync(m3.workspacePath, { readOnly: true });
      try {
        assert.equal(db3.prepare("PRAGMA foreign_key_check").all().length, 0);
      } finally {
        db3.close();
      }
    } finally {
      rmSync(dir3, { recursive: true, force: true });
    }
  } finally {
    rmSync(dir1, { recursive: true, force: true });
    rmSync(dir2, { recursive: true, force: true });
  }
});
