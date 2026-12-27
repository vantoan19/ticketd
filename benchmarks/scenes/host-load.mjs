// Measures host CPU load outside the benchmark so noisy runs are clearly flagged.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";

export const DEFAULT_BUSY_THRESHOLD_CORES = 1.0;

/**
 * Samples total CPU cores consumed by all processes on this machine over `seconds`.
 * Uses Windows process CPU deltas on win32, /proc/stat on Linux, and os.loadavg() on macOS.
 */
export function sampleHostCores(seconds = 3) {
  const duration = Math.max(1, Math.round(seconds));
  if (process.platform === "win32") {
    const script = `$a=@{}; Get-Process | ForEach-Object { if ($null -ne $_.CPU) { $a[$_.Id] = $_.CPU } }; Start-Sleep ${duration}; $n = 0.0; Get-Process | ForEach-Object { if ($null -ne $_.CPU -and $a.ContainsKey($_.Id)) { $d = $_.CPU - $a[$_.Id]; if ($d -gt 0) { $n += $d } } }; [Console]::Out.Write(($n / ${duration}).ToString('0.000', [Globalization.CultureInfo]::InvariantCulture))`;
    const raw = execFileSync(
      "powershell.exe",
      ["-NoProfile", "-NonInteractive", "-Command", script],
      { encoding: "utf8" },
    ).trim();
    const cores = Number(raw);
    return Number.isFinite(cores) ? cores : NaN;
  }

  if (process.platform === "linux" && fs.existsSync("/proc/stat")) {
    const readTicks = () => {
      const line = fs
        .readFileSync("/proc/stat", "utf8")
        .split("\n")
        .find((l) => l.startsWith("cpu "));
      if (!line) return null;
      const parts = line.trim().split(/\s+/).slice(1).map(Number);
      const idle = (parts[3] ?? 0) + (parts[4] ?? 0);
      const total = parts.reduce((sum, n) => sum + n, 0);
      return { busy: total - idle, total };
    };
    const before = readTicks();
    Atomics.wait(
      new Int32Array(new SharedArrayBuffer(4)),
      0,
      0,
      duration * 1000,
    );
    const after = readTicks();
    if (before && after && after.total > before.total) {
      const cpuCount = os.cpus().length || 1;
      return (
        ((after.busy - before.busy) / (after.total - before.total)) * cpuCount
      );
    }
  }

  // Fallback (e.g. macOS): 1-minute load average.
  return os.loadavg()[0];
}

/**
 * Evaluates collected host-load samples against `thresholdCores`.
 * Returns `{ quiet, peakCores, thresholdCores, noisySamples, warning, summary }`.
 */
export function evaluateHostLoad(
  samples,
  thresholdCores = DEFAULT_BUSY_THRESHOLD_CORES,
) {
  const valid = (samples ?? []).filter(
    (s) => s && typeof s.cores === "number" && Number.isFinite(s.cores),
  );
  if (valid.length === 0) {
    return {
      quiet: false,
      peakCores: NaN,
      thresholdCores,
      noisySamples: [],
      warning:
        "No host load samples were recorded; quietness could not be verified.",
      summary: "no samples recorded",
    };
  }

  const peakCores = Math.max(...valid.map((s) => s.cores));
  const avgCores = valid.reduce((sum, s) => sum + s.cores, 0) / valid.length;
  const noisySamples = valid.filter((s) => s.cores > thresholdCores);
  const quiet = noisySamples.length === 0;
  const summary = `peak ${peakCores.toFixed(2)} cores, avg ${avgCores.toFixed(2)} cores, threshold ${thresholdCores.toFixed(2)} cores (${valid.length} samples)`;

  const warning = quiet
    ? null
    : `Computer was too busy during ${noisySamples.length}/${valid.length} check(s) (${noisySamples.map((s) => `${s.phase}: ${s.cores.toFixed(2)} cores`).join(", ")}); numbers do not count.`;

  return {
    quiet,
    peakCores,
    avgCores,
    thresholdCores,
    noisySamples,
    warning,
    summary,
  };
}
