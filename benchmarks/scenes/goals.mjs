// The eleven speed goals from the specification (dcae04e2-f8f3-4b2c-952a-5132789c005f),
// plus median aggregation and comparison table rendering.

export const SPEC_GOALS = [
  {
    id: "typing_p95_ms",
    scene: "typing",
    label: "A letter shows while an agent works (95 of 100)",
    target: 50,
    unit: "ms",
    decimals: 0,
    baselineMain: "53 ms",
  },
  {
    id: "page_return_max_ms",
    scene: "interact",
    label: "Coming back to a page (slowest page)",
    target: 150,
    unit: "ms",
    decimals: 0,
    baselineMain: "303–846 ms",
  },
  {
    id: "page_first_max_ms",
    scene: "interact",
    label: "Opening a page, ticket or Chat for the first time",
    target: 400,
    unit: "ms",
    decimals: 0,
    baselineMain: "333–991 ms",
  },
  {
    id: "launch_rows_ms",
    scene: "launch",
    label: "Start to first tickets",
    target: 2000,
    unit: "ms",
    decimals: 0,
    baselineMain: "2,100 ms",
  },
  {
    id: "cli_command_p95_ms",
    scene: "cli",
    label: "A command answers (95 of 100)",
    target: 100,
    unit: "ms",
    decimals: 0,
    baselineMain: "55–90 ms (281 ms busiest Chat)",
  },
  {
    id: "openchat_cores",
    scene: "openchat",
    label: "One agent works, its Chat is open (CPU)",
    target: 1.0,
    unit: "cores",
    decimals: 2,
    baselineMain: "2.62 cores",
    secondary: {
      id: "openchat_read_mbs",
      target: 20,
      unit: "MB/s",
      decimals: 1,
      baselineMain: "740 MB/s",
    },
  },
  {
    id: "working_cores",
    scene: "working",
    label: "One agent works, another page is open",
    target: 0.5,
    unit: "cores",
    decimals: 2,
    baselineMain: "1.57 cores",
  },
  {
    id: "idle_cores",
    scene: "idle",
    label: "Nothing is running",
    target: 0.05,
    unit: "cores",
    decimals: 3,
    baselineMain: "0.020 cores",
  },
  {
    id: "saving_herd_p50_ms",
    scene: "saving-herd",
    label: "A save, after 55 other Chats were opened",
    target: 100,
    unit: "ms",
    decimals: 0,
    baselineMain: "676 ms",
  },
  {
    id: "rpwaits_ticket_max_s",
    scene: "rpwaits",
    label: "Longest ticket save during the daily restore point",
    target: 2.0,
    unit: "s",
    decimals: 2,
    baselineMain: "145.00 s",
  },
  {
    id: "idle_renderer_private_mb",
    scene: "idle",
    label: "The page's memory (private working set)",
    target: 400,
    unit: "MB",
    decimals: 0,
    baselineMain: "571 MB (after day)",
  },
];

export const EXTRA_DIAGNOSTIC_ROWS = [
  {
    id: "openchat_read_mbs",
    scene: "openchat",
    label: "One agent works, its Chat open (disk read)",
    target: 20,
    unit: "MB/s",
    decimals: 1,
  },
  {
    id: "openchat_open_ms",
    scene: "openchat",
    label: "Open busiest Chat (chat_open)",
    target: 400,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "working_label_ms",
    scene: "working",
    label: '"Working" label while agent works (chat_overview)',
    target: 200,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "syncspin_cores",
    scene: "syncspin",
    label: "Sync icon turning (renderer + GPU)",
    target: 0.15,
    unit: "cores",
    decimals: 2,
  },
  {
    id: "launch_cpu_s",
    scene: "launch",
    label: "Processor time one start takes",
    target: 12,
    unit: "s",
    decimals: 1,
  },
];

export function median(values) {
  const valid = (values ?? []).filter(
    (v) => typeof v === "number" && Number.isFinite(v),
  );
  if (valid.length === 0) return NaN;
  valid.sort((a, b) => a - b);
  const mid = Math.floor(valid.length / 2);
  return valid.length % 2 === 1
    ? valid[mid]
    : (valid[mid - 1] + valid[mid]) / 2;
}

export function quantile(values, q) {
  const valid = (values ?? []).filter(
    (v) => typeof v === "number" && Number.isFinite(v),
  );
  if (valid.length === 0) return NaN;
  valid.sort((a, b) => a - b);
  const idx = Math.min(valid.length - 1, Math.round((valid.length - 1) * q));
  return valid[idx];
}

function formatNumber(value, decimals) {
  if (!Number.isFinite(value)) return "—";
  return value.toFixed(decimals);
}

function formatValueWithUnit(value, decimals, unit) {
  if (!Number.isFinite(value)) return "—";
  return `${value.toFixed(decimals)} ${unit}`;
}

export function evaluateResults(summary) {
  const metrics = summary.metrics ?? {};
  const evaluateRow = (spec) => {
    const entry = metrics[spec.id] ?? { a: [], b: [] };
    const aMedian = median(entry.a);
    const bMedian = median(entry.b);
    const aMet = Number.isFinite(aMedian) ? aMedian <= spec.target : null;
    const bMet = Number.isFinite(bMedian) ? bMedian <= spec.target : null;
    return {
      ...spec,
      aValues: entry.a ?? [],
      bValues: entry.b ?? [],
      aMedian,
      bMedian,
      aMet,
      bMet,
    };
  };

  const goals = SPEC_GOALS.map(evaluateRow);
  const diagnostics = EXTRA_DIAGNOSTIC_ROWS.map(evaluateRow).filter(
    (row) => Number.isFinite(row.aMedian) || Number.isFinite(row.bMedian),
  );

  return {
    aName: summary.aName ?? "A",
    bName: summary.bName ?? "B",
    rounds: summary.rounds ?? 1,
    scale: summary.scale ?? 1,
    hostLoad: summary.hostLoad,
    goals,
    diagnostics,
  };
}

export function renderComparisonTable(evaluated) {
  const lines = [];
  lines.push(
    `Speed scenes comparison: ${evaluated.aName} vs ${evaluated.bName} (${evaluated.rounds} round(s), scale ${evaluated.scale}x)`,
  );
  lines.push("");

  const host = evaluated.hostLoad;
  if (host) {
    if (host.quiet) {
      lines.push(`Computer load: quiet (${host.summary})`);
    } else {
      lines.push(
        `WARNING: COMPUTER WAS TOO BUSY — TIMINGS DO NOT COUNT (${host.summary})`,
      );
      if (host.warning) lines.push(`  ${host.warning}`);
    }
    lines.push("");
  }

  const header = [
    "Goal / metric".padEnd(52),
    "Goal".padStart(12),
    evaluated.aName.padStart(14),
    evaluated.bName.padStart(14),
    "Status (B)".padStart(12),
  ].join("  ");
  lines.push(header);
  lines.push("-".repeat(header.length));

  const formatRow = (row) => {
    const goalStr = formatValueWithUnit(row.target, row.decimals, row.unit);
    const aStr = formatValueWithUnit(row.aMedian, row.decimals, row.unit);
    const bStr = formatValueWithUnit(row.bMedian, row.decimals, row.unit);
    const status =
      row.bMet === null
        ? "not run"
        : row.bMet
          ? "MET"
          : `MISS (+${formatNumber(row.bMedian - row.target, row.decimals)})`;
    return [
      row.label.padEnd(52),
      goalStr.padStart(12),
      aStr.padStart(14),
      bStr.padStart(14),
      status.padStart(12),
    ].join("  ");
  };

  for (const row of evaluated.goals) {
    lines.push(formatRow(row));
  }

  if (evaluated.diagnostics.length > 0) {
    lines.push("");
    lines.push("Additional scene diagnostics:");
    lines.push("-".repeat(header.length));
    for (const row of evaluated.diagnostics) {
      lines.push(formatRow(row));
    }
  }

  const measuredGoals = evaluated.goals.filter((g) => g.bMet !== null);
  const metA = evaluated.goals.filter((g) => g.aMet === true).length;
  const metB = evaluated.goals.filter((g) => g.bMet === true).length;
  lines.push("");
  lines.push(
    `Measured goals: ${measuredGoals.length}/${evaluated.goals.length} — ${evaluated.aName} met ${metA}, ${evaluated.bName} met ${metB}.`,
  );
  if (host && !host.quiet) {
    lines.push(
      "Verdict: INVALID (computer was too busy; re-run on an idle machine so numbers count).",
    );
  }
  return lines.join("\n");
}
