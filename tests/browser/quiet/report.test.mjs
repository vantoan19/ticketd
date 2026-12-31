import assert from "node:assert/strict";
import { test } from "node:test";

import {
  buildReport,
  exitCode,
  isDisturbance,
  parseArgs,
  refusal,
  stats,
} from "./report.mjs";

test("the guard needs both the variable and the flag", () => {
  const set = { TICKETD_QUIET_TEST_COMPUTER: "1" };
  const flag = { testComputer: true };
  assert.match(refusal({}, {}), /Refused/);
  assert.match(refusal(set, {}), /Refused/);
  assert.match(refusal({}, flag), /Refused/);
  assert.match(refusal({ TICKETD_QUIET_TEST_COMPUTER: "0" }, flag), /Refused/);
  assert.equal(refusal(set, flag), null);
  assert.equal(refusal({}, { watchOnly: true }), null);
});

test("arguments after -- belong to the other command", () => {
  const options = parseArgs([
    "--seconds",
    "60",
    "--ignore",
    "node",
    "--",
    "a.exe",
    "--i-am-a-test-computer",
  ]);
  assert.equal(options.seconds, 60);
  assert.deepEqual(options.ignore, ["node"]);
  assert.deepEqual(options.command, ["a.exe", "--i-am-a-test-computer"]);
  assert.equal(options.testComputer, false);
  assert.throws(() => parseArgs(["--seconds", "soon"]));
  assert.throws(() => parseArgs(["--report"]));
  assert.throws(() => parseArgs(["--unknown"]));
});

test("only foreign events count", () => {
  const rules = { appPid: 1, ignore: ["Conhost.exe"] };
  const cases = [
    [{ kind: "front", pid: 1, wanted: true, name: "quiet" }, false],
    [{ kind: "front", pid: 1, wanted: false, name: "quiet" }, true],
    [{ kind: "front", pid: 2, wanted: false, name: "other" }, true],
    [{ kind: "window", pid: 2, name: "conhost" }, false],
    [{ kind: "flash", pid: 2, name: "conhost" }, false],
    [{ kind: "sound", pid: 2, name: "conhost", new: false, peak: 0.2 }, true],
    [{ kind: "sound", pid: 2, name: "other", new: false, peak: 0 }, false],
    [{ kind: "sound", pid: 2, name: "other", new: true, peak: 0 }, true],
    [{ kind: "clipboard", pid: 0, name: "unknown" }, true],
    [{ kind: "keys", count: 2 }, true],
  ];
  for (const [event, expected] of cases)
    assert.equal(isDisturbance(event, rules), expected, JSON.stringify(event));
});

test("median, p95 and maximum", () => {
  assert.deepEqual(stats(Array.from({ length: 100 }, (_, i) => 100 - i)), {
    samples: 100,
    median: 50.5,
    p95: 95,
    max: 100,
  });
  assert.deepEqual(stats([3]), { samples: 1, median: 3, p95: 3, max: 3 });
  assert.equal(stats([]).median, null);
});

test("the report groups disturbances and decides the exit code", () => {
  const samples = ["typing", "switching"].flatMap((of) =>
    Array.from({ length: 100 }, () => ({ kind: "sample", of, ms: 8 })),
  );
  const quiet = buildReport([{ kind: "ready" }, ...samples, { kind: "done" }], {
    appPid: 1,
    ignore: [],
  });
  assert.deepEqual(quiet.disturbances, []);
  assert.deepEqual(quiet.notSeen, []);
  assert.equal(quiet.typing.samples, 100);
  assert.equal(exitCode(quiet), 0);
  assert.equal(exitCode({ ...quiet, command: { code: 3 } }), 1);
  assert.equal(exitCode({ ...quiet, error: "ended early" }), 1);

  const loud = buildReport(
    [
      { kind: "keys", t: "a", count: 2 },
      { kind: "keys", t: "b", count: 3 },
      { kind: "sound", t: "c", pid: 2, name: "x", new: true, peak: 0.1 },
      { kind: "sound", t: "d", pid: 2, name: "x", new: false, peak: 0.4 },
    ],
    { appPid: 1, ignore: [] },
  );
  assert.deepEqual(loud.disturbances, [
    { kind: "keys", time: "a", count: 5 },
    { kind: "sound", time: "c", process: "x", pid: 2, count: 2, peak: 0.4 },
  ]);
  assert.deepEqual(loud.counts, { keys: 5, sound: 2 });
  assert.match(loud.notSeen[0], /fewer than 100/);
  assert.equal(exitCode(loud), 1);
});
