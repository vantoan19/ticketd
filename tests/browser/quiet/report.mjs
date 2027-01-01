// The deciding parts of the quiet test: arguments, guard, which events count, statistics, report.
export const PROVOCATIONS = {
  focus: "front",
  keys: "keys",
  pointer: "pointer",
  selection: "selection",
  clipboard: "clipboard",
  window: "window",
  flash: "flash",
  sound: "sound",
  notification: "notification",
};

const FLAG = "--i-am-a-test-computer";

export function parseArgs(argv) {
  const split = argv.indexOf("--");
  const own = split < 0 ? argv : argv.slice(0, split);
  const options = {
    command: split < 0 ? [] : argv.slice(split + 1),
    ignore: [],
    seconds: 600,
    report: null,
    testComputer: false,
    watchOnly: false,
    selfTest: false,
  };
  for (let i = 0; i < own.length; i++) {
    const name = own[i];
    const value = () => {
      if (own[i + 1] === undefined) throw new Error(`${name} needs a value`);
      return own[++i];
    };
    if (name === FLAG) options.testComputer = true;
    else if (name === "--watch-only") options.watchOnly = true;
    else if (name === "--self-test") options.selfTest = true;
    else if (name === "--report") options.report = value();
    else if (name === "--ignore") options.ignore.push(value());
    else if (name === "--seconds") options.seconds = Number(value());
    else throw new Error(`Unknown argument: ${name}`);
  }
  if (!Number.isInteger(options.seconds) || options.seconds < 1)
    throw new Error("--seconds needs a whole number above 0");
  return options;
}

// Why this computer must be left alone, or null. --watch-only only reads, so it needs neither.
export function refusal(env, options) {
  if (options.watchOnly) return null;
  if (env.TICKETD_QUIET_TEST_COMPUTER === "1" && options.testComputer)
    return null;
  return `Refused: this test types, moves the pointer, changes the clipboard and takes the focus. Run it only on a test computer or a hosted runner, with TICKETD_QUIET_TEST_COMPUTER=1 set and ${FLAG} given.`;
}

const bare = (name) => name.toLowerCase().replace(/\.exe$/, "");

export function isDisturbance(event, { appPid, ignore }) {
  const ignored = () => ignore.map(bare).includes(bare(event.name));
  switch (event.kind) {
    case "front":
      return !(event.pid === appPid && event.wanted) && !ignored();
    case "window":
    case "flash":
      return !ignored();
    case "sound":
      return event.new || event.peak > 0.0001;
    default:
      return true;
  }
}

export function stats(samples) {
  const sorted = [...samples].sort((a, b) => a - b);
  const n = sorted.length;
  if (!n) return { samples: 0, median: null, p95: null, max: null };
  const round = (ms) => Math.round(ms * 10) / 10;
  return {
    samples: n,
    median: round((sorted[(n - 1) >> 1] + sorted[n >> 1]) / 2),
    p95: round(sorted[Math.ceil(n * 0.95) - 1]),
    max: round(sorted[n - 1]),
  };
}

// Events of one kind from one program become one entry, with the first time and a count.
export function buildReport(events, { appPid, ignore, watchOnly }) {
  const disturbances = new Map();
  const counts = {};
  const samples = { typing: [], switching: [] };
  const notSeen = new Set();
  for (const event of events) {
    if (event.kind === "sample") samples[event.of].push(event.ms);
    else if (event.kind === "notSeen") notSeen.add(event.what);
    else if (event.kind === "ready" || event.kind === "done") continue;
    else if (isDisturbance(event, { appPid, ignore })) {
      const { kind, t, pid, name, peak } = event;
      const count = event.count ?? 1;
      const key = [kind, pid, name, event.class].join("|");
      const entry = disturbances.get(key) ?? {
        kind,
        time: t,
        ...(name !== undefined && { process: name, pid }),
        ...(event.class !== undefined && { class: event.class }),
        count: 0,
      };
      entry.count += count;
      if (peak !== undefined) entry.peak = Math.max(peak, entry.peak ?? 0);
      disturbances.set(key, entry);
      counts[kind] = (counts[kind] ?? 0) + count;
    }
  }
  const typing = stats(samples.typing);
  const switching = stats(samples.switching);
  if (!watchOnly && Math.min(typing.samples, switching.samples) < 100)
    notSeen.add("delays: fewer than 100 samples, run for longer");
  return {
    disturbances: [...disturbances.values()],
    counts,
    typing,
    switching,
    notSeen: [...notSeen],
    ignored: ignore,
  };
}

// 0 only when the watch ran to its end, saw nothing, and the other command ended well.
export function exitCode({ disturbances, error, command }) {
  return disturbances.length || error || (command && command.code !== 0)
    ? 1
    : 0;
}
