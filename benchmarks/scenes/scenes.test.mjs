// Run directly with: node --test benchmarks/scenes/scenes.test.mjs
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, existsSync, readFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";

import {
  SPEC_GOALS,
  evaluateResults,
  renderComparisonTable,
} from "./goals.mjs";
import { evaluateHostLoad } from "./host-load.mjs";
import {
  buildIsolatedEnv,
  parsePosixPsOutput,
  verifyIsolatedPath,
} from "./app.mjs";
import { generateWorkspace } from "./generate-workspace.mjs";
import { DEFAULT_SCENES, parseArgs } from "./run.mjs";
import {
  SYNC_SPIN_TARGET_SELECTOR,
  countDeliveredPerfSteps,
} from "./scenes.mjs";

test("goals: defines the specification and workflow Board targets", () => {
  assert.equal(SPEC_GOALS.length, 13);
  assert.deepEqual(
    SPEC_GOALS.filter(({ scene }) => scene === "workflow-board").map(
      ({ target }) => target,
    ),
    [400, 150],
  );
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

test("goals: marks Goal 6 as MISS when CPU cores meet goal but disk read exceeds 20 MB/s", () => {
  const evaluated = evaluateResults({
    aName: "main",
    bName: "branch",
    rounds: 3,
    scale: 1,
    hostLoad: evaluateHostLoad([{ phase: "before round 1", cores: 0.2 }], 1.0),
    metrics: {
      openchat_cores: { a: [2.5, 2.6, 2.7], b: [0.65, 0.7, 0.68] },
      openchat_read_mbs: { a: [720, 740, 730], b: [34.5, 36.0, 35.2] },
    },
  });
  const goal6 = evaluated.goals.find((g) => g.id === "openchat_cores");
  assert.ok(goal6);
  assert.equal(goal6.bMet, false);
  const table = renderComparisonTable(evaluated);
  const goal6Line = table
    .split("\n")
    .find((line) => line.includes(goal6.label));
  assert.ok(goal6Line);
  assert.match(goal6Line, /MISS/);
  assert.doesNotMatch(goal6Line, /\bMET\b/);
  assert.doesNotMatch(goal6Line, /\+-/);
});

test("goals: marks Goal 6 as MET when both CPU cores and disk read meet targets", () => {
  const evaluated = evaluateResults({
    aName: "main",
    bName: "branch",
    rounds: 3,
    scale: 1,
    hostLoad: evaluateHostLoad([{ phase: "before round 1", cores: 0.2 }], 1.0),
    metrics: {
      openchat_cores: { a: [2.6], b: [0.72] },
      openchat_read_mbs: { a: [740], b: [12.4] },
      rpwaits_files_max_s: { a: [14.2], b: [0.35] },
      rpwaits_failures: { a: [2], b: [0] },
      saving_herd_delivered: { a: [12], b: [12] },
      saving_herd_expected: { a: [12], b: [12] },
    },
  });
  const goal6 = evaluated.goals.find((g) => g.id === "openchat_cores");
  assert.equal(goal6.bMet, true);
  const table = renderComparisonTable(evaluated);
  assert.match(table, /Longest Files browse during daily restore point/);
  assert.match(table, /Failed operations during daily restore point/);
  assert.match(table, /Delivered steps in open Chat/);
  assert.match(table, /Expected steps in open Chat/);
});

test("run: default scenes include rpwaits and exclude opt-in syncspin", () => {
  assert.ok(DEFAULT_SCENES.includes("rpwaits"));
  assert.ok(!DEFAULT_SCENES.includes("syncspin"));
});

test("run: parseArgs resolves --b-workspace for cross-migration runs", () => {
  const opts = parseArgs(["--b-workspace", "tmp/ws-b"]);
  assert.equal(opts.bWorkspaceDir, path.resolve("tmp/ws-b"));
  assert.ok(DEFAULT_SCENES.includes("rpwaits"));
});

test("scenes: SYNC_SPIN_TARGET_SELECTOR targets direct-child glyph or svg, never nested svg", () => {
  assert.equal(
    SYNC_SPIN_TARGET_SELECTOR,
    "[data-sync-status-trigger] > .sync-status-glyph, [data-sync-status-trigger] > svg",
  );
  const parts = SYNC_SPIN_TARGET_SELECTOR.split(",").map((s) => s.trim());
  assert.ok(parts.includes("[data-sync-status-trigger] > .sync-status-glyph"));
  assert.ok(parts.includes("[data-sync-status-trigger] > svg"));
  for (const part of parts) {
    assert.doesNotMatch(part, /\[data-sync-status-trigger\]\s+svg$/);
  }
});

test("scenes: countDeliveredPerfSteps counts unique completed steps inside ChatChange items", () => {
  const delivered = countDeliveredPerfSteps([
    {
      seq: 1,
      kind: "item",
      item: {
        kind: "steps",
        steps: [
          {
            state: "running",
            command: "git status --short; echo 0 synthetic payload data",
          },
          {
            state: "done",
            command: "git status --short; echo 1 synthetic payload data",
          },
        ],
      },
    },
    {
      seq: 2,
      kind: "item",
      item: {
        kind: "steps",
        steps: [
          {
            state: "done",
            command: "git status --short; echo 0 synthetic payload data",
          },
          {
            state: "done",
            command: "git status --short; echo 1 synthetic payload data",
          },
          {
            state: "done",
            target: "echo 2 synthetic payload data",
          },
        ],
      },
    },
    { seq: 3, kind: "chat", chat: { id: "c1" } },
    { kind: "item", item: { id: "perf-1-legacy-9", state: "done" } },
  ]);
  assert.equal(delivered, 4);
});

test("app: parsePosixPsOutput walks process tree and classifies WebView roles", () => {
  const sample = [
    "  100     1  20480  00:01:12.50 /usr/local/bin/ticketd-desktop",
    "  101   100 102400  00:00:08.25 /usr/lib/webkit2gtk/WebKitWebProcess 1 2",
    "  102   101  40960  00:00:03.00 /usr/lib/webkit2gtk/WebKitGPUProcess",
    "  200     1  15000  00:10:00.00 /usr/bin/unrelated",
  ].join("\n");
  const parsed = parsePosixPsOutput(sample, 100);
  assert.equal(parsed.length, 3);
  assert.deepEqual(
    parsed.map((p) => p.role),
    ["app", "renderer", "gpu-process"],
  );
  assert.equal(parsed[0].cpu, 72.5);
  assert.equal(parsed[1].privateMB, 100);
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

    // Validate SQLite integrity and synthetic-only content (no host paths leaked).
    assert.doesNotThrow(() =>
      verifyIsolatedPath(m1.workspacePath, dir1, "workspacePath"),
    );
    assert.doesNotThrow(() => verifyIsolatedPath(m1.repoDir, dir1, "repoDir"));
    const checkoutPath = path.resolve(process.cwd());
    const manifestText = readFileSync(path.join(dir1, "manifest.json"), "utf8");
    assert.ok(
      !manifestText.includes(checkoutPath),
      "manifest must not reference the repository checkout path",
    );

    const db = new DatabaseSync(m1.workspacePath, { readOnly: true });
    try {
      const fk = db.prepare("PRAGMA foreign_key_check").all();
      assert.equal(
        fk.length,
        0,
        `foreign key errors: ${JSON.stringify(fk.slice(0, 5))}`,
      );

      const validToolStates = new Set([
        "running",
        "completed",
        "failed",
        "declined",
        "unknown",
      ]);
      const toolStates = db
        .prepare("SELECT DISTINCT state FROM chat_tools")
        .all()
        .map((r) => r.state);
      assert.ok(toolStates.length > 0, "expected generated chat_tools rows");
      for (const state of toolStates) {
        assert.ok(
          validToolStates.has(state),
          `invalid chat_tools.state: ${state}`,
        );
      }

      const validTurnOrigins = new Set(["harness", "ticketd"]);
      const turnOrigins = db
        .prepare(
          "SELECT DISTINCT origin_by FROM chat_turns WHERE origin_by IS NOT NULL",
        )
        .all()
        .map((r) => r.origin_by);
      for (const origin of turnOrigins) {
        assert.ok(
          validTurnOrigins.has(origin),
          `invalid chat_turns.origin_by: ${origin}`,
        );
      }

      const queuedUserMessages = db
        .prepare(
          `SELECT COUNT(*) AS count FROM chat_messages m
           WHERE m.role = 'user' AND m.sub_agent_id IS NULL
             AND NOT EXISTS (
               SELECT 1 FROM chat_submission_attempts a
               WHERE a.message_id = m.id
                 AND (a.delivery IN ('possible', 'acknowledged', 'uncertain')
                      OR a.turn_id IS NOT NULL OR a.decision = 'discarded')
             )`,
        )
        .get();
      assert.equal(
        queuedUserMessages.count,
        0,
        "generated user messages should have acknowledged submission attempts",
      );

      const ticketRows = db
        .prepare("SELECT reference, title FROM tickets LIMIT 50")
        .all();
      assert.ok(ticketRows.length > 0);
      for (const row of ticketRows) {
        assert.match(row.reference, /^T-SY\d+$/);
        assert.match(row.title, /#\d+$/);
      }

      const planNames = db
        .prepare("SELECT name FROM plans LIMIT 20")
        .all()
        .map((r) => r.name);
      assert.ok(planNames.includes("Alpha Launch Plan"));
      for (const name of planNames) {
        assert.match(name, /Plan/);
      }

      const chatTitles = db
        .prepare("SELECT title FROM chats LIMIT 20")
        .all()
        .map((r) => r.title);
      assert.ok(chatTitles.includes("Alpha Launch Implementation Stream"));
      for (const title of chatTitles) {
        assert.ok(
          title === "Alpha Launch Implementation Stream" ||
            title.startsWith("Stream "),
          `unexpected non-synthetic chat title: ${title}`,
        );
      }

      const projectPaths = db
        .prepare("SELECT path FROM projects")
        .all()
        .map((r) => r.path);
      for (const projPath of projectPaths) {
        assert.doesNotThrow(() =>
          verifyIsolatedPath(projPath, dir1, "project.path"),
        );
      }

      const leakedHostMarkers = [
        checkoutPath,
        homedir(),
        process.env.APPDATA,
        process.env.LOCALAPPDATA,
      ].filter(Boolean);
      const textRows = [
        ...ticketRows.map((r) => r.title),
        ...planNames,
        ...chatTitles,
      ].join("\n");
      for (const hostPath of leakedHostMarkers) {
        assert.ok(
          !textRows.includes(hostPath),
          `synthetic text leaked host path: ${hostPath}`,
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
