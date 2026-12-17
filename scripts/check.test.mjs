import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import RequireVitestPass from "./require-vitest-pass.mjs";

const check = path.join(path.dirname(fileURLToPath(import.meta.url)), "check");

// Runs scripts/check with stub `cargo` and `npm` first on PATH. The stubs only record the
// command line they were given, so the test sees exactly what check asks the tools to do.
function run(args, { nextest = true, env = {}, extraStubs = {} } = {}) {
  const dir = mkdtempSync(path.join(tmpdir(), "check-test-"));
  const log = path.join(dir, "calls.log");
  const stub = (name, body) => {
    const file = path.join(dir, name);
    writeFileSync(file, `#!/usr/bin/env bash\n${body}\n`);
    chmodSync(file, 0o755);
  };
  stub(
    "cargo",
    `if [[ "$1" == nextest && "$2" == --version ]]; then exit ${nextest ? 0 : 1}; fi
echo "cargo $*" >> "${log}"`,
  );
  stub("npm", `echo "npm $*" >> "${log}"`);
  for (const [name, body] of Object.entries(extraStubs)) {
    stub(name, body(log));
  }
  // The fast job runs these tests with real CI variables; scripts/check must not write to them.
  const inherited = { ...process.env };
  for (const name of [
    "GITHUB_OUTPUT",
    "GITHUB_STEP_SUMMARY",
    "PLAN_LABELS",
    "GITHUB_EVENT_NAME",
  ])
    delete inherited[name];
  // Through bash: native Node on Windows cannot start an extensionless script by its shebang.
  const result = spawnSync("bash", [check, ...args], {
    encoding: "utf8",
    env: {
      ...inherited,
      CI: "",
      RUNNER_OS: "Linux",
      ...env,
      PATH: `${dir}${path.delimiter}${process.env.PATH}`,
    },
  });
  let calls = [];
  try {
    calls = readFileSync(log, "utf8").trim().split("\n");
  } catch {
    // No tool was called.
  }
  return {
    status: result.status,
    stdout: result.stdout,
    stderr: result.stderr,
    calls,
  };
}

test("rust runs every test through nextest, then the doc-tests", () => {
  const { status, calls } = run(["rust"]);
  assert.equal(status, 0);
  assert.deepEqual(calls, [
    "cargo nextest run --workspace --locked",
    "cargo test --doc --workspace --locked",
  ]);
});

test("rust partition k/n becomes a nextest hash partition, and only shard 1 runs the doc-tests", () => {
  const first = run(["rust", "--partition", "1/3"]);
  assert.equal(first.status, 0);
  assert.deepEqual(first.calls, [
    "cargo nextest run --workspace --locked --partition hash:1/3",
    "cargo test --doc --workspace --locked",
  ]);
  const second = run(["rust", "--partition", "2/3"]);
  assert.equal(second.status, 0);
  assert.deepEqual(second.calls, [
    "cargo nextest run --workspace --locked --partition hash:2/3",
  ]);
});

test("rust --no-doc skips doc-tests, and only applies to rust", () => {
  const plain = run(["rust", "--no-doc"]);
  assert.equal(plain.status, 0);
  assert.deepEqual(plain.calls, ["cargo nextest run --workspace --locked"]);

  const sharded = run(["rust", "--partition", "1/2", "--no-doc"], {
    env: { RUNNER_OS: "macOS" },
  });
  assert.equal(sharded.status, 0);
  assert.deepEqual(sharded.calls, [
    "cargo nextest run --workspace --locked --partition hash:1/2",
  ]);

  assert.equal(run(["fast", "--no-doc"]).status, 2);
  assert.equal(run(["ui", "--no-doc"]).status, 2);
  assert.equal(run(["clippy", "--no-doc"]).status, 2);
});

test("the single Linux CI shard runs all Rust targets and doc-tests", () => {
  const { calls } = run(["rust", "--partition=1/1"], { env: { CI: "true" } });
  assert.deepEqual(calls, [
    "cargo nextest run --workspace --locked --profile ci --no-tests fail --partition hash:1/1",
    "cargo test --doc --workspace --locked",
  ]);
});

test("CI moves Chat host integration tests to the last shard only for two-way macOS runs", () => {
  const early = "kind(test) and not binary_id(=ticketd-chat-host::integration)";
  for (const [os, partition, selection, ostype = "linux-gnu"] of [
    ["Windows", "1/3", "--test * --partition count:1/2"],
    ["Windows", "2/3", "--test * --partition count:2/2"],
    ["Windows", "3/3", "-E not kind(test)"],
    ["macOS", "1/2", `--test * -E ${early}`],
    ["macOS", "2/2", `-E not (${early})`],
    ["macOS", "1/3", "--test * --partition hash:1/2"],
    ["", "2/2", `-E not (${early})`, "darwin24"],
    ["Linux", "2/2", "-E not kind(test)", "darwin24"],
  ]) {
    const { status, calls } = run(
      ["rust", "--partition", partition, "--no-doc"],
      { env: { CI: "true", RUNNER_OS: os, OSTYPE: ostype } },
    );
    assert.equal(status, 0);
    assert.deepEqual(calls, [
      `cargo nextest run --workspace --locked --profile ci --no-tests fail ${selection}`,
    ]);
  }
});

test("local Windows partitions still spread neighboring tests across all shards", () => {
  const { calls } = run(["rust", "--partition", "3/3"], {
    env: { RUNNER_OS: "Windows" },
  });
  assert.deepEqual(calls, [
    "cargo nextest run --workspace --locked --partition count:3/3",
  ]);
});

test("rust without nextest still runs every test, and says how to get nextest", () => {
  const { status, stderr, calls } = run(["rust"], { nextest: false });
  assert.equal(status, 0);
  assert.deepEqual(calls, ["cargo test --workspace --locked --no-fail-fast"]);
  assert.match(stderr, /cargo-nextest/);
});

test("rust refuses a partition it cannot honor instead of running everything in every shard", () => {
  const { status, stderr, calls } = run(["rust", "--partition", "1/2"], {
    nextest: false,
  });
  assert.notEqual(status, 0);
  assert.match(stderr, /cargo-nextest/);
  assert.deepEqual(calls, []);
});

test("a malformed partition is a usage error", () => {
  for (const bad of ["0/3", "4/3", "1", "a/b", "1/0", "1/2/3"]) {
    const { status, stderr, calls } = run(["rust", "--partition", bad]);
    assert.equal(status, 2, bad);
    assert.match(stderr, /usage/, bad);
    assert.deepEqual(calls, [], bad);
  }
  assert.equal(run(["rust", "--partition"]).status, 2);
});

test("a partition only applies to rust and ui", () => {
  assert.equal(run(["fast", "--partition", "1/2"]).status, 2);
  assert.equal(run(["clippy", "--partition", "1/2"]).status, 2);
});

test("plan needs a base revision and takes no partition", () => {
  assert.equal(run(["plan"]).status, 2);
  assert.equal(run(["plan", "HEAD", "--partition", "1/2"]).status, 2);
  assert.equal(run(["rust", "HEAD"]).status, 2);
  assert.equal(run(["plan", "HEAD", "HEAD"]).status, 2);
});

test("plan prints the change plan and runs no build tool", () => {
  // A push plans everything whatever the diff says, so this does not depend on the checkout.
  const { status, stdout, calls } = run(["plan", "HEAD"], {
    env: { GITHUB_EVENT_NAME: "push" },
  });
  assert.equal(status, 0);
  assert.match(stdout, /frontend lane: true/);
  assert.match(stdout, /rust lane:\s+true/);
  assert.deepEqual(calls, []);
});

test("clippy runs on its own", () => {
  const { status, calls } = run(["clippy"]);
  assert.equal(status, 0);
  assert.equal(calls.length, 1);
  assert.match(
    calls[0] ?? "",
    /^cargo clippy --workspace --all-targets --locked -- -D warnings/,
  );
});

const reporters =
  "--reporter default --reporter ../../scripts/require-vitest-pass.mjs";

test("Vitest rejects a skipped-only workspace and accepts one passing case", (t) => {
  const file = (...states) => ({
    children: {
      allTests: (state) => states.filter((result) => result === state).values(),
    },
  });
  const reporter = new RequireVitestPass();
  const skipped = file("skipped", "skipped");
  const previous = process.exitCode;
  t.after(() => {
    process.exitCode = previous;
  });
  t.mock.method(console, "error", () => {});
  reporter.onTestRunEnd([skipped, file("passed")], [], "passed");
  assert.equal(process.exitCode, previous);
  reporter.onTestRunEnd([skipped], [], "passed");
  assert.equal(process.exitCode, 1);
});

test("ui shards every workspace except the single-file Claude bridge, which runs once", () => {
  const { workspaces } = JSON.parse(
    readFileSync(new URL("../package.json", import.meta.url), "utf8"),
  );
  const bridge = "apps/chat-bridge-claude";
  const sharded = workspaces
    .filter((workspace) => workspace !== bridge)
    .map((workspace) => `--workspace ${workspace}`)
    .join(" ");
  const first = run(["ui", "--partition", "1/3"]);
  assert.equal(first.status, 0);
  assert.deepEqual(first.calls, [
    `npm run test ${sharded} -- --shard 1/3 ${reporters}`,
    `npm test --workspace ${bridge} -- ${reporters}`,
  ]);
  const second = run(["ui", "--partition", "2/3"]);
  assert.equal(second.status, 0);
  assert.deepEqual(second.calls, [
    `npm run test ${sharded} -- --shard 2/3 ${reporters}`,
  ]);
  const ci = run(["ui", "--partition", "1/4"], { env: { CI: "true" } });
  assert.deepEqual(ci.calls, [
    `npm run test ${sharded} -- --shard 1/4 ${reporters}`,
    `npm test --workspace ${bridge} -- ${reporters}`,
  ]);
});

test("custom ui partitions allow shards larger than a workspace's file count", () => {
  assert.deepEqual(run(["ui", "--partition", "7/8"]).calls, [
    "npm run test --workspaces -- --shard 7/8 --passWithNoTests",
  ]);
});

test("ui without a partition runs the whole frontend suite", () => {
  assert.deepEqual(run(["ui"]).calls, ["npm test"]);
  assert.deepEqual(run(["ui"], { env: { CI: "true" } }).calls, [
    `npm run test --workspaces -- ${reporters}`,
  ]);
});

test("slow runs Clippy, then the Rust tests, then the frontend tests", () => {
  const { calls } = run(["slow"]);
  assert.deepEqual(
    calls.map((call) => call.split(" ").slice(0, 3).join(" ")),
    [
      "cargo clippy --workspace",
      "cargo nextest run",
      "cargo test --doc",
      "npm test",
    ],
  );
});

test("fast runs all independent checks in parallel and reports failures cleanly", () => {
  const ok = run(["fast"], {
    extraStubs: {
      node: (log) => `echo "node $1" >> "${log}"`,
      git: (log) => `echo "git $*" >> "${log}"`,
    },
  });
  assert.equal(ok.status, 0, ok.stderr);
  assert.deepEqual([...ok.calls].sort(), [
    "cargo fmt --all -- --check",
    "git diff --cached --check",
    "git diff --check",
    "node --test",
    "node scripts/check-bridge-contract.mjs",
    "node scripts/check-docs.mjs",
    "node scripts/check-versions.mjs",
    "npm exec --no -- markdownlint-cli2",
    "npm run format:check",
    "npm run lint",
    "npm run typecheck",
  ]);

  const failed = run(["fast"], {
    extraStubs: {
      node: (log) => `echo "node $1" >> "${log}"`,
      git: (log) => `echo "git $*" >> "${log}"`,
      npm: (log) => `echo "npm $*" >> "${log}"
if [[ "$*" == "run lint" ]]; then echo "lint boom"; exit 1; fi`,
    },
  });
  assert.equal(failed.status, 1);
  assert.match(failed.stdout, /lint boom/);
  assert.match(failed.stderr, /fast check failed \(eslint, exit 1\)/);
  assert.ok(failed.calls.includes("npm run typecheck"));
});
