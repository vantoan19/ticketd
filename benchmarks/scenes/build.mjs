#!/usr/bin/env node
// Builds an isolated perf-lab desktop + CLI binary pair from a checkout into an output directory.
// Usage: node benchmarks/scenes/build.mjs <repo-dir> <out-dir> [--profile measure|debug]
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const args = process.argv.slice(2);
let repoDir = null;
let outDir = null;
let profile = "measure";

for (let i = 0; i < args.length; i += 1) {
  const arg = args[i];
  if (arg === "--profile") {
    profile = args[++i];
  } else if (!repoDir) {
    repoDir = path.resolve(arg);
  } else if (!outDir) {
    outDir = path.resolve(arg);
  } else {
    throw new Error(`Unexpected argument: ${arg}`);
  }
}

if (!repoDir || !outDir) {
  console.error(
    "Usage: node benchmarks/scenes/build.mjs <repo-dir> <out-dir> [--profile measure|debug]",
  );
  process.exit(2);
}

const confPath = path.join(import.meta.dirname, "tauri.perflab.conf.json");
const tauriConfig = fs.readFileSync(confPath, "utf8");
const rustflags = [process.env.RUSTFLAGS, "--cfg ticketd_perf_lab"]
  .filter(Boolean)
  .join(" ");

const env = {
  ...process.env,
  TAURI_CONFIG: tauriConfig,
  RUSTFLAGS: rustflags,
};

console.log(`Building frontend + bridge in ${repoDir}...`);
const isWin = process.platform === "win32";
execFileSync(
  isWin ? (process.env.ComSpec ?? "cmd.exe") : "npm",
  isWin ? ["/d", "/s", "/c", "npm.cmd", "run", "build"] : ["run", "build"],
  {
    cwd: repoDir,
    stdio: "inherit",
    env,
  },
);

const profileArgs = profile !== "debug" ? ["--profile", profile] : [];
console.log(`Building perf-lab binaries (${profile}) in ${repoDir}...`);
execFileSync(
  "cargo",
  [
    "build",
    "--locked",
    ...profileArgs,
    "-p",
    "ticketd-cli",
    "--features",
    "perf-lab",
  ],
  { cwd: repoDir, stdio: "inherit", env },
);
execFileSync(
  "cargo",
  [
    "build",
    "--locked",
    ...profileArgs,
    "-p",
    "ticketd-desktop",
    "--features",
    "perf-lab,tauri/custom-protocol",
  ],
  { cwd: repoDir, stdio: "inherit", env },
);

const targetBase = process.env.CARGO_TARGET_DIR
  ? path.resolve(process.env.CARGO_TARGET_DIR)
  : path.join(repoDir, "target");
const binDir = path.join(targetBase, profile);
const ext = process.platform === "win32" ? ".exe" : "";

fs.mkdirSync(outDir, { recursive: true });
for (const name of [`ticketd${ext}`, `ticketd-desktop${ext}`]) {
  const src = path.join(binDir, name);
  const dst = path.join(outDir, name);
  fs.copyFileSync(src, dst);
  console.log(`Copied ${dst}`);
}
