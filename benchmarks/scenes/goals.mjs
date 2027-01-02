// Speed goals, median aggregation and comparison table rendering.

export const SPEC_GOALS = [
  {
    id: "typing_p95_ms",
    scene: "typing",
    label: "A letter shows while an agent works (95 of 100)",
    target: 50,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "page_return_max_ms",
    scene: "interact",
    label: "Coming back to a page (slowest page)",
    target: 150,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "page_first_max_ms",
    scene: "interact",
    label: "Opening a page, ticket or Chat for the first time",
    target: 400,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "workflow_board_first_max_ms",
    scene: "workflow-board",
    label: "All tickets, open Board and filter by type (slowest first page)",
    target: 400,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "workflow_board_return_ms",
    scene: "workflow-board",
    label: "Return to a Board filtered by type",
    target: 150,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "launch_rows_ms",
    scene: "launch",
    label: "Start to first usable Today control or ticket row",
    target: 2000,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "cli_command_p95_ms",
    scene: "cli",
    label: "A command answers (95 of 100)",
    target: 100,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "openchat_cores",
    scene: "openchat",
    label: "One agent works, its Chat is open (CPU + disk)",
    target: 1.0,
    unit: "cores",
    decimals: 2,
    secondary: {
      id: "openchat_read_mbs",
      target: 20,
      unit: "MB/s",
      decimals: 1,
    },
  },
  {
    id: "working_cores",
    scene: "working",
    label: "One agent works, another page is open",
    target: 0.5,
    unit: "cores",
    decimals: 2,
  },
  {
    id: "idle_cores",
    scene: "idle",
    label: "Nothing is running",
    target: 0.05,
    unit: "cores",
    decimals: 3,
  },
  {
    id: "saving_herd_p50_ms",
    scene: "saving-herd",
    label: "A save, after 55 other Chats were opened",
    target: 100,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "rpwaits_ticket_max_s",
    scene: "rpwaits",
    label: "Longest ticket save during the daily restore point",
    target: 2.0,
    unit: "s",
    decimals: 2,
  },
  {
    id: "interact_renderer_private_mb",
    scene: "interact",
    label: "The page's memory after navigation (private WS)",
    target: 400,
    unit: "MB",
    decimals: 0,
  },
];

export const EXTRA_DIAGNOSTIC_ROWS = [
  {
    id: "design_frames_ms",
    scene: "design",
    label: "A Design of 111 screens: frames and titles",
    target: 300,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "design_pictures_ms",
    scene: "design",
    label: "A Design of 111 screens: ready pictures",
    target: 500,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "design_frame_p95_ms",
    scene: "design",
    label: "Moving and zooming it, 95% of frames",
    target: 20,
    unit: "ms",
    decimals: 1,
  },
  {
    id: "design_memory_mb",
    scene: "design",
    label: "Memory the open Design adds",
    target: 300,
    unit: "MB",
    decimals: 0,
  },
  {
    id: "launch_cold_ms",
    scene: "launch",
    label: "First usable control on a fresh WebView profile",
    target: 2000,
    unit: "ms",
    decimals: 0,
  },
  {
    id: "launch_choice_ms",
    scene: "launch",
    label: "First available ticket on Today when the chooser opens",
    target: null,
    unit: "ms",
    decimals: 0,
  },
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
    id: "saving_herd_delivered",
    scene: "saving-herd",
    label: "Delivered steps in open Chat (saving-herd)",
    target: null,
    unit: "steps",
    decimals: 0,
  },
  {
    id: "saving_herd_expected",
    scene: "saving-herd",
    label: "Expected steps in open Chat (saving-herd)",
    target: null,
    unit: "steps",
    decimals: 0,
  },
  {
    id: "rpwaits_files_max_s",
    scene: "rpwaits",
    label: "Longest Files browse during daily restore point",
    target: 2.0,
    unit: "s",
    decimals: 2,
  },
  {
    id: "rpwaits_failures",
    scene: "rpwaits",
    label: "Failed operations during daily restore point",
    target: 0,
    unit: "err",
    decimals: 0,
  },
  {
    id: "idle_renderer_private_mb",
    scene: "idle",
    label: "Idle page memory (private working set)",
    target: 400,
    unit: "MB",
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
  const combineMet = (primary, secondary) => {
    if (primary === null && secondary === null) return null;
    if (primary === false || secondary === false) return false;
    if (primary === true) return true;
    return secondary;
  };
  const evaluateRow = (spec) => {
    const entry = metrics[spec.id] ?? { a: [], b: [] };
    const aMedian = median(entry.a);
    const bMedian = median(entry.b);
    const hasTarget = typeof spec.target === "number";
    const aPrimaryMet =
      hasTarget && Number.isFinite(aMedian) ? aMedian <= spec.target : null;
    const bPrimaryMet =
      hasTarget && Number.isFinite(bMedian) ? bMedian <= spec.target : null;

    let secondary = null;
    if (spec.secondary) {
      const secEntry = metrics[spec.secondary.id] ?? { a: [], b: [] };
      const secAMedian = median(secEntry.a);
      const secBMedian = median(secEntry.b);
      secondary = {
        ...spec.secondary,
        aValues: secEntry.a ?? [],
        bValues: secEntry.b ?? [],
        aMedian: secAMedian,
        bMedian: secBMedian,
        aMet: Number.isFinite(secAMedian)
          ? secAMedian <= spec.secondary.target
          : null,
        bMet: Number.isFinite(secBMedian)
          ? secBMedian <= spec.secondary.target
          : null,
      };
    }

    const aMet = secondary
      ? combineMet(aPrimaryMet, secondary.aMet)
      : aPrimaryMet;
    const bMet = secondary
      ? combineMet(bPrimaryMet, secondary.bMet)
      : bPrimaryMet;

    return {
      ...spec,
      aValues: entry.a ?? [],
      bValues: entry.b ?? [],
      aMedian,
      bMedian,
      aPrimaryMet,
      bPrimaryMet,
      aMet,
      bMet,
      ...(secondary ? { secondary } : {}),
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
    "Status (B)".padStart(18),
  ].join("  ");
  lines.push(header);
  lines.push("-".repeat(header.length));

  const formatRow = (row) => {
    const goalStr =
      typeof row.target === "number"
        ? formatValueWithUnit(row.target, row.decimals, row.unit)
        : "—";
    const aStr = formatValueWithUnit(row.aMedian, row.decimals, row.unit);
    const bStr = formatValueWithUnit(row.bMedian, row.decimals, row.unit);
    let status;
    if (typeof row.target !== "number") {
      status = Number.isFinite(row.bMedian) ? "info" : "not run";
    } else if (row.bMet === null) {
      status = "not run";
    } else if (row.bMet) {
      status = "MET";
    } else if (row.bPrimaryMet !== false && row.secondary?.bMet === false) {
      const sec = row.secondary;
      status = `MISS (+${formatNumber(sec.bMedian - sec.target, sec.decimals)} ${sec.unit})`;
    } else {
      status = `MISS (+${formatNumber(row.bMedian - row.target, row.decimals)})`;
    }
    return [
      row.label.padEnd(52),
      goalStr.padStart(12),
      aStr.padStart(14),
      bStr.padStart(14),
      status.padStart(18),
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
