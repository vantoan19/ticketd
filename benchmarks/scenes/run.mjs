#!/usr/bin/env node
// One local command to run the speed scenes on two builds in turn (A/B, B/A, ...)
// against a made-up generated Workspace, check host load, and print results beside spec goals.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

import { generateWorkspace } from "./generate-workspace.mjs";
import { evaluateResults, renderComparisonTable } from "./goals.mjs";
import {
  DEFAULT_BUSY_THRESHOLD_CORES,
  evaluateHostLoad,
  sampleHostCores,
} from "./host-load.mjs";
import { ALL_SCENES, runSceneByName } from "./scenes.mjs";

export const DEFAULT_SCENES = ALL_SCENES.filter((s) => s !== "syncspin");

function parseArgs(argv) {
  const opts = {
    aName: "main",
    aExe: null,
    aCli: null,
    bName: "branch",
    bExe: null,
    bCli: null,
    scenes: [...DEFAULT_SCENES],
    rounds: 3,
    scale: 1,
    seed: 20261225,
    workspaceDir: null,
    outDir: null,
    busyThreshold: DEFAULT_BUSY_THRESHOLD_CORES,
    loadSampleSeconds: 3,
    keepWorkspace: false,
    generateOnly: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    const next = () => {
      if (i + 1 >= argv.length) throw new Error(`Missing value for ${flag}`);
      return argv[++i];
    };
    switch (flag) {
      case "--a-name":
        opts.aName = next();
        break;
      case "--a-exe":
        opts.aExe = path.resolve(next());
        break;
      case "--a-cli":
        opts.aCli = path.resolve(next());
        break;
      case "--b-name":
        opts.bName = next();
        break;
      case "--b-exe":
        opts.bExe = path.resolve(next());
        break;
      case "--b-cli":
        opts.bCli = path.resolve(next());
        break;
      case "--scenes": {
        const raw = next();
        opts.scenes =
          raw === "all"
            ? [...ALL_SCENES]
            : raw
                .split(",")
                .map((s) => s.trim())
                .filter(Boolean);
        break;
      }
      case "--rounds":
        opts.rounds = Number(next());
        break;
      case "--scale":
        opts.scale = Number(next());
        break;
      case "--seed":
        opts.seed = Number(next());
        break;
      case "--workspace":
        opts.workspaceDir = path.resolve(next());
        break;
      case "--out":
        opts.outDir = path.resolve(next());
        break;
      case "--busy-threshold":
        opts.busyThreshold = Number(next());
        break;
      case "--load-sample-seconds":
        opts.loadSampleSeconds = Number(next());
        break;
      case "--keep-workspace":
        opts.keepWorkspace = true;
        break;
      case "--generate-only":
        opts.generateOnly = true;
        break;
      case "-h":
      case "--help":
        opts.help = true;
        break;
      default:
        throw new Error(`Unknown option: ${flag}`);
    }
  }
  return opts;
}

function usage() {
  return [
    "Usage: node benchmarks/scenes/run.mjs [options]",
    "",
    "Runs the speed scenes on two perf-lab builds in alternating A/B, B/A rounds",
    "against a generated, zero-real-data Workspace and prints results beside spec goals.",
    "",
    "Options:",
    "  --a-name <label>          Label for build A (default: main)",
    "  --a-exe <path>            Path to build A ticketd-desktop binary",
    "  --a-cli <path>            Path to build A ticketd CLI binary",
    "  --b-name <label>          Label for build B (default: branch)",
    "  --b-exe <path>            Path to build B ticketd-desktop binary",
    "  --b-cli <path>            Path to build B ticketd CLI binary",
    `  --scenes <list|all>       Comma-separated scenes (default: ${DEFAULT_SCENES.join(",")}; opt-in: syncspin)`,
    "  --rounds <N>              Number of alternating rounds (default: 3)",
    "  --scale <1|3>             Synthetic Workspace size multiplier (default: 1)",
    "  --seed <int>              PRNG seed for deterministic Workspace generation",
    "  --workspace <dir>         Reuse an existing generated Workspace directory",
    "  --out <dir>               Directory to write results.json and summary.txt",
    "  --busy-threshold <cores>  Host CPU core threshold for quietness (default: 1.0)",
    "  --keep-workspace          Do not delete the generated temporary Workspace",
    "  --generate-only           Only generate the synthetic Workspace and print stats",
  ].join("\n");
}

export async function main(argv = process.argv.slice(2)) {
  const opts = parseArgs(argv);
  if (opts.help) {
    console.log(usage());
    return;
  }

  for (const scene of opts.scenes) {
    if (!ALL_SCENES.includes(scene)) {
      throw new Error(
        `Unknown scene "${scene}". Valid scenes: ${ALL_SCENES.join(", ")}`,
      );
    }
  }
  if (!Number.isInteger(opts.rounds) || opts.rounds < 1) {
    throw new Error(`--rounds must be a positive integer (got ${opts.rounds})`);
  }
  if (!Number.isFinite(opts.scale) || opts.scale <= 0) {
    throw new Error(`--scale must be positive (got ${opts.scale})`);
  }

  const isolatedRoot = fs.mkdtempSync(
    path.join(os.tmpdir(), "ticketd-speed-scenes-"),
  );
  const ownedWorkspace = !opts.workspaceDir;
  const workspaceDir =
    opts.workspaceDir ?? path.join(isolatedRoot, "workspace");

  try {
    let manifest;
    const manifestPath = path.join(workspaceDir, "manifest.json");
    if (opts.workspaceDir && fs.existsSync(manifestPath)) {
      manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
      console.log(
        `Reusing generated Workspace at ${workspaceDir} (scale ${manifest.scale}x).`,
      );
    } else {
      const cliPath = opts.aCli ?? opts.bCli;
      if (!cliPath) {
        throw new Error(
          "Provide --a-cli (or --b-cli) so the generator can initialize the schema with ticketd.",
        );
      }
      console.log(
        `Generating synthetic ${opts.scale}x Workspace at ${workspaceDir}...`,
      );
      manifest = await generateWorkspace({
        outDir: workspaceDir,
        cliPath,
        scale: opts.scale,
        seed: opts.seed,
        writeFiles: true,
      });
      console.log(
        `Generated ${manifest.counts.tickets} tickets, ${manifest.counts.documents} Documents, ${manifest.counts.attachments} files (${manifest.counts.quarantinedAttachments} quarantined), ${manifest.counts.chats} Chats (busiest: ${manifest.counts.busiestChatSteps} steps, ${manifest.counts.busiestChatSubAgentSteps} sub-agent).`,
      );
    }

    if (opts.generateOnly) {
      return;
    }

    if (!opts.aExe || !opts.bExe) {
      throw new Error(
        "Both --a-exe and --b-exe are required to run scenes (or pass --generate-only).",
      );
    }

    const loadSamples = [];
    const recordLoad = (phase) => {
      const cores = sampleHostCores(opts.loadSampleSeconds);
      loadSamples.push({ phase, cores, at: new Date().toISOString() });
      console.log(
        `[host load] ${phase}: ${Number.isFinite(cores) ? cores.toFixed(2) : "NaN"} cores`,
      );
    };

    const metrics = {};
    const recordMetrics = (side, measured) => {
      for (const [key, value] of Object.entries(measured ?? {})) {
        if (!metrics[key]) metrics[key] = { a: [], b: [] };
        metrics[key][side].push(value);
      }
    };

    const rawRuns = [];
    for (let round = 1; round <= opts.rounds; round += 1) {
      recordLoad(`before round ${round}`);
      const order =
        round % 2 === 1
          ? [
              { side: "a", name: opts.aName, exe: opts.aExe, cli: opts.aCli },
              { side: "b", name: opts.bName, exe: opts.bExe, cli: opts.bCli },
            ]
          : [
              { side: "b", name: opts.bName, exe: opts.bExe, cli: opts.bCli },
              { side: "a", name: opts.aName, exe: opts.aExe, cli: opts.aCli },
            ];

      for (const scene of opts.scenes) {
        for (const build of order) {
          console.log(
            `==> round ${round}/${opts.rounds}: ${scene} (${build.name})`,
          );
          const result = await runSceneByName(scene, {
            exe: build.exe,
            cli: build.cli,
            isolatedRoot,
            sourceWorkspace: manifest.workspacePath,
            manifest,
            runLabel: `r${round}-${build.side}`,
          });
          recordMetrics(build.side, result.metrics);
          rawRuns.push({
            round,
            scene,
            side: build.side,
            build: build.name,
            ...result,
          });
        }
      }
      recordLoad(`after round ${round}`);
    }

    const hostLoad = evaluateHostLoad(loadSamples, opts.busyThreshold);
    const evaluated = evaluateResults({
      aName: opts.aName,
      bName: opts.bName,
      rounds: opts.rounds,
      scale: manifest.scale,
      hostLoad,
      metrics,
    });
    const table = renderComparisonTable(evaluated);
    console.log("\n" + table + "\n");

    if (opts.outDir) {
      fs.mkdirSync(opts.outDir, { recursive: true });
      fs.writeFileSync(
        path.join(opts.outDir, "results.json"),
        JSON.stringify(
          { evaluated, hostLoad, loadSamples, manifest, rawRuns },
          null,
          2,
        ),
      );
      fs.writeFileSync(path.join(opts.outDir, "summary.txt"), `${table}\n`);
    }
  } finally {
    if (ownedWorkspace && !opts.keepWorkspace) {
      fs.rmSync(isolatedRoot, { recursive: true, force: true });
    } else if (opts.keepWorkspace) {
      console.log(`Kept generated Workspace at ${workspaceDir}`);
    }
  }
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href
) {
  main().catch((error) => {
    console.error(`error: ${error.message}`);
    process.exit(1);
  });
}
