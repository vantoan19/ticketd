import { expect, test, vi } from "vitest";
import {
  subAgentSchema,
  type ChatSnapshot,
  type ChatStatus,
  type LinkedRecord,
  type RecordChange,
  type Step,
  type SubAgent,
  type TranscriptItem,
} from "@/features/chats/client";
import {
  applyChange,
  firstLinks,
  reopened,
  firstNew,
  markerText,
  orderedLinks,
  rowStatus,
  unseenFrom,
  receiptLine,
  turns,
  workedFor,
  type TranscriptPart,
  type Turn,
  chatTime,
  turnClock,
  turnSpanText,
  commandLine,
  ticketdParts,
  composerControls,
  composerPlaceholder,
  steerableQueued,
  subAgentSecondLine,
  duration,
  problemNotice,
  canScheduleContinue,
  continueButtonLabel,
  limitWhenLabel,
  scheduledContinueText,
  mergeSteps,
  stepWords,
} from "@/features/chats/model";
import {
  chatState,
  hostProblem,
  type ProblemInput,
} from "@/features/chats/mock-client";

/** The notice for a problem as the host would send it for Codex. */
const noticeOf = (problem: ProblemInput, harness = "Codex") =>
  problemNotice(hostProblem(problem, harness), harness);

const at = "2026-11-10T10:00:00Z";
const snapshot = (): ChatSnapshot => ({
  chat: chatState({ id: "c1", title: "Limiter" }),
  items: [{ id: "r1", at, kind: "response", text: "Hel", state: "streaming" }],
  cursor: 4,
});

test("streamed text is appended to its response in order", () => {
  const next = applyChange(snapshot(), {
    seq: 5,
    kind: "text",
    item_id: "r1",
    text: "lo",
  });
  expect(next).toMatchObject({ cursor: 5, items: [{ text: "Hello" }] });
});

test("an item change replaces the item with the same id and appends a new one", () => {
  let next = applyChange(snapshot(), {
    seq: 5,
    kind: "item",
    item: { id: "r1", at, kind: "response", text: "Done.", state: "complete" },
  });
  next = applyChange(next as ChatSnapshot, {
    seq: 6,
    kind: "item",
    item: { id: "u2", at, kind: "user", text: "Thanks", delivery: "sending" },
  });
  expect((next as ChatSnapshot).items.map((item) => item.id)).toEqual([
    "r1",
    "u2",
  ]);
  expect((next as ChatSnapshot).items[0]).toMatchObject({ text: "Done." });
});

test("a chat state change keeps unchanged nested fields reference-stable", () => {
  const before = snapshot();
  const base = {
    ...before,
    chat: {
      ...before.chat,
      links: [
        {
          kind: "ticket" as const,
          id: "t1",
          reference: "T-1",
          title: "Ticket one",
          status: "In progress",
        },
      ],
      sub_agents: [
        subAgentSchema.parse({
          id: "a1",
          title: "Researcher",
          status: "completed",
          started_at: at,
          steps_count: 3,
          files_changed: 1,
        }),
      ],
    },
  };
  const incoming = structuredClone(base.chat);
  incoming.title = "Renamed";
  const next = applyChange(base, {
    seq: base.cursor + 1,
    kind: "chat",
    chat: incoming,
  });
  expect(next).not.toBe("resync");
  const updated = next as ChatSnapshot;
  expect(updated.chat.title).toBe("Renamed");
  expect(updated.chat.links).toBe(base.chat.links);
  expect(updated.chat.sub_agents).toBe(base.chat.sub_agents);
  expect(updated.chat.folder).toBe(base.chat.folder);
  expect(updated.chat.harness).toBe(base.chat.harness);
});

test("a reopened Chat keeps the sub-agent counts on show until they are counted again", () => {
  const agent = (id: string, steps_count?: number, files_changed?: number) =>
    subAgentSchema.parse({
      id,
      title: id,
      status: "completed",
      started_at: at,
      ...(steps_count !== undefined && { steps_count }),
      ...(files_changed !== undefined && { files_changed }),
    });
  const chat = (...sub_agents: SubAgent[]): ChatSnapshot => ({
    chat: { ...chatState({ id: "c1", title: "Limiter" }), sub_agents },
    items: [],
    cursor: 9,
  });
  const counts = reopened(
    chat(agent("early", 12, 3), agent("late", 4, 1)),
    chat(agent("early"), agent("late", 5, 2), agent("new")),
  ).chat.sub_agents.map((item) => [item.steps_count, item.files_changed]);
  expect(counts).toEqual([
    [12, 3],
    [5, 2],
    [undefined, undefined],
  ]);
});

test("a gap in the sequence, or a resync marker, asks for a fresh snapshot", () => {
  const skipped = { seq: 7, kind: "text", item_id: "r1", text: "!" } as const;
  expect(applyChange(snapshot(), skipped)).toBe("resync");
  expect(applyChange(snapshot(), { seq: 5, kind: "resync" })).toBe("resync");
});

test("a change the snapshot already includes is ignored", () => {
  const before = snapshot();
  const old = { seq: 4, kind: "text", item_id: "r1", text: "x" } as const;
  expect(applyChange(before, old)).toBe(before);
});

const step = (over: Partial<Step> & Pick<Step, "kind">): Step => ({
  target: "",
  ...over,
});
const paths = (...texts: string[]) => texts.map((text) => ({ text }));
/** A row as one line: code targets in backticks, then the suffix after " · ". */
const line = (s: Step) => {
  const words = stepWords(s);
  const text = words.parts
    .map((part) => (part.code ? `\`${part.text}\`` : part.text))
    .join(" ");
  return words.suffix ? `${text} · ${words.suffix.text}` : text;
};

// The rows of the #366 design's fixtures, as the host classifies them.
test.each<[Step, string, string]>([
  [
    step({ kind: "read", targets: paths("src/auth/limiter.ts") }),
    "Read `src/auth/limiter.ts`",
    "",
  ],
  [
    step({ kind: "read", targets: paths("a.ts", "b.ts", "c.ts") }),
    "Read 3 files",
    "",
  ],
  [
    step({ kind: "search", targets: [{ text: "RateLimiter", scope: "src" }] }),
    "Searched for `RateLimiter` in `src`",
    "",
  ],
  [
    step({ kind: "search", targets: paths("*.test.ts") }),
    "Searched for `*.test.ts`",
    "",
  ],
  [
    step({
      kind: "search",
      targets: [{ text: "legacyLimiter", scope: "src" }],
      no_matches: true,
    }),
    "Searched for `legacyLimiter` in `src` · No matches",
    "",
  ],
  [
    step({
      kind: "search",
      targets: [
        { text: "a", scope: "src" },
        { text: "b", scope: "lib" },
      ],
    }),
    "Searched for `a` and `b`",
    "",
  ],
  [
    step({ kind: "read", variant: "list", targets: paths("src/auth") }),
    "Listed `src/auth`",
    "",
  ],
  [step({ kind: "read", variant: "list", targets: [] }), "Listed files", ""],
  [
    step({ kind: "edit", targets: paths("src/auth/config.ts") }),
    "Edited `src/auth/config.ts`",
    "",
  ],
  [
    step({ kind: "delete", targets: paths("coverage/*.json", "coverage") }),
    "Deleted `coverage/*.json` and `coverage`",
    "",
  ],
  [
    step({ kind: "run", command: "npm run typecheck", folder: "apps/desktop" }),
    "Ran `npm run typecheck`",
    "in apps/desktop",
  ],
  [
    step({ kind: "run", variant: "script", targets: paths("python3") }),
    "Ran a `python3` script",
    "",
  ],
  [
    step({
      kind: "run",
      command: "npm run test:limiter",
      state: "failed",
      exit_code: 1,
    }),
    "Run `npm run test:limiter` · Failed",
    "Exit 1",
  ],
  [
    step({
      kind: "run",
      command: "npm run test:e2e",
      state: "failed",
      exit_code: 124,
      timed_out: true,
      duration_ms: 600_000,
    }),
    "Run `npm run test:e2e` · Timed out",
    "Stopped after 10m",
  ],
  [
    step({ kind: "delete", targets: paths("node_modules"), state: "declined" }),
    "Delete `node_modules` · Declined",
    "",
  ],
  [
    step({ kind: "run", command: "npm run dev", state: "not_finished" }),
    "Run `npm run dev` · Not finished",
    "",
  ],
  [
    step({ kind: "run", command: "npm run bench", state: "unknown" }),
    "Run `npm run bench` · Not confirmed",
    "",
  ],
  [
    step({ kind: "read", targets: paths("a.ts"), state: "running" }),
    "Reading `a.ts`",
    "",
  ],
  [
    step({ kind: "web", targets: paths("tauri updater") }),
    "Searched the web for “tauri updater”",
    "",
  ],
  [
    step({ kind: "web", variant: "fetch", targets: paths("docs.rs/serde") }),
    "Fetched `docs.rs/serde`",
    "",
  ],
  [
    step({ kind: "create", targets: paths("a.ts", "b.ts", "c.ts") }),
    "Created 3 files",
    "",
  ],
  [
    step({ kind: "other", targets: paths("mcp__linear__get_issue") }),
    "Used `mcp__linear__get_issue`",
    "",
  ],
  [step({ kind: "other", target: "TaskOutput" }), "Used TaskOutput", ""],
  [
    step({ kind: "other", target: "ticketd gave Codex this Chat's context" }),
    "ticketd gave Codex this Chat's context",
    "",
  ],
  [
    step({ kind: "read", targets: [{ text: "a.ts", lines: [40, 90] }] }),
    "Read `a.ts`",
    "lines 40–90",
  ],
])("a step reads as one line: %#", (s, row, detail) => {
  expect(line(s)).toBe(row);
  expect(stepWords(s).detail).toBe(detail);
});

test("a command shows its exit and elapsed time but only names a different folder", () => {
  const command = step({
    kind: "run",
    folder: "/code/web",
    exit_code: 1,
    duration_ms: 4000,
  });
  expect(stepWords(command, undefined, "/code/web").detail).toBe("Exit 1 · 4s");
  expect(stepWords(command, undefined, "/code").detail).toBe(
    "Exit 1 · 4s · in /code/web",
  );
});

test("a command shows its first line, and its name says its outcome", () => {
  const words = stepWords(
    step({ kind: "run", command: "python3 -c '\nprint(1)'", state: "failed" }),
  );
  // The line is cut before the quote it opens, never inside it.
  expect(words.parts[1]?.text).toBe("python3 -c");
  expect(words.label).toBe("Run python3 -c, Failed");
});

test("a command's first line never ends in an open quote or bracket", () => {
  // One line is as it is, even when it looks open.
  expect(commandLine("echo 'a")).toBe("echo 'a");
  expect(commandLine('python3 -I -c "\nprint(1)"')).toBe("python3 -I -c");
  expect(commandLine("node -e '\nx'")).toBe("node -e");
  expect(commandLine("run $(\nls)")).toBe("run");
  expect(commandLine("make test (cd a &&\n ls)")).toBe("make test");
  expect(commandLine("cat a.txt \\\n | wc -l")).toBe("cat a.txt");
  // Closed quotes and brackets stay, and a heredoc keeps its tag.
  expect(commandLine("grep 'a b' (x)\nnext")).toBe("grep 'a b' (x)");
  expect(commandLine("python3 -I - <<'EOF'\nprint(1)\nEOF")).toBe(
    "python3 -I - <<'EOF'",
  );
  expect(commandLine('say "a \\" b" and\nmore')).toBe('say "a \\" b" and');
});

test("the same ticketd call said again is one clause", () => {
  const evidence = (reference: string) => ({
    verb: "add" as const,
    words: [{ text: "evidence to" }, { text: reference, code: true }],
  });
  const said = (...calls: ReturnType<typeof evidence>[]) =>
    stepWords(step({ kind: "run", ticketd: calls, state: "done" })).label;
  expect(said(evidence("T-12"), evidence("T-12"), evidence("T-12"))).toBe(
    "Added evidence to T-12 (3 times)",
  );
  // Different records are different clauses, said in full.
  expect(said(evidence("T-12"), evidence("T-13"))).toBe(
    "Added evidence to T-12 and evidence to T-13",
  );
  expect(
    ticketdParts([evidence("T-12"), evidence("T-12")], 0).map((p) => p.text),
  ).toEqual(["Adding", "evidence to", "T-12", "(2 times)"]);
});

test("a call made again after another keeps its place in the order", () => {
  const set = (to: string) => ({
    verb: "set" as const,
    words: [{ text: "T-12", code: true }, { text: `to ${to}` }],
  });
  const said = (...calls: ReturnType<typeof set>[]) =>
    stepWords(step({ kind: "run", ticketd: calls, state: "done" })).label;
  // In progress, Done, In progress is three clauses in that order, not "(2 times)" first.
  expect(said(set("In progress"), set("Done"), set("In progress"))).not.toMatch(
    /times/,
  );
  expect(
    ticketdParts([set("In progress"), set("Done"), set("In progress")], 1)
      .map((p) => p.text)
      .join(" "),
  ).toBe("Set T-12 to In progress , T-12 to Done and T-12 to In progress");
  // Adjacent repeats still count.
  expect(said(set("Done"), set("Done"), set("In progress"))).toContain(
    "Done (2 times)",
  );
});

test("a ticketd sentence too long for a row reads the harness's description", () => {
  const calls = ["T-12", "T-13", "T-14"].flatMap((reference) => [
    { verb: "read" as const, words: [{ text: reference, code: true }] },
    {
      verb: "set" as const,
      words: [{ text: reference, code: true }, { text: "to In review" }],
    },
    {
      verb: "post" as const,
      words: [{ text: "an update on" }, { text: reference, code: true }],
    },
  ]);
  const long = step({
    kind: "run",
    ticketd: calls,
    description: "Move three tickets to review",
  });
  expect(stepWords(long).parts).toEqual([
    { text: "Move three tickets to review" },
  ]);
  // Without a description the sentence stays; a short one never gives way.
  expect(stepWords({ ...long, description: undefined }).label).toContain(
    "then set it to In review",
  );
  const short = step({
    kind: "run",
    ticketd: calls.slice(0, 1),
    description: "Look at a ticket",
  });
  expect(stepWords(short).label).toBe("Read T-12");
});

test("a command with a description reads the description, and one without reads its first line", () => {
  const run = (over: Partial<Step>) =>
    step({ kind: "run", target: "npm test", command: "npm test", ...over });
  const described = run({ description: "Run the unit tests" });
  expect(line(described)).toBe("Run the unit tests");
  expect(stepWords(described).label).toBe("Run the unit tests");
  // Running: the same words (the row adds the clock); failed: the outcome follows.
  expect(line({ ...described, state: "running" })).toBe("Run the unit tests");
  expect(line({ ...described, state: "failed" })).toBe(
    "Run the unit tests · Failed",
  );
  expect(stepWords({ ...described, state: "failed" }).label).toBe(
    "Run the unit tests, Failed",
  );
  // No description: the command's first line, set apart as one muted line.
  const plain = stepWords(run({ command: "npm test\n--watch" }));
  expect(plain.parts).toEqual([
    { text: "Ran" },
    { text: "npm test", code: true, command: true },
  ]);
  // ticketd calls keep their sentences, and a script reads the description too.
  const ticketd = run({
    description: "Move the ticket",
    ticketd: [{ verb: "set", words: [{ text: "T-1", code: true }] }],
  });
  expect(line(ticketd)).not.toContain("Move the ticket");
  expect(line(run({ variant: "script", description: "Check the icons" }))).toBe(
    "Check the icons",
  );
});

test("a path in a row is a path part, and a glob scope is not", () => {
  const parts = (s: Step) => stepWords(s).parts;
  expect(
    parts(step({ kind: "read", targets: paths("gen/icons.py") }))[1],
  ).toEqual({
    text: "gen/icons.py",
    code: true,
    path: true,
  });
  expect(
    parts(step({ kind: "search", targets: [{ text: "x", scope: "src" }] }))[3],
  ).toEqual({ text: "src", code: true, path: true });
  expect(
    parts(
      step({ kind: "search", targets: [{ text: "x", scope: "src/**/*.ts" }] }),
    )[3],
  ).toEqual({ text: "src/**/*.ts", code: true });
  // A search's pattern is not a path.
  expect(parts(step({ kind: "search", targets: paths("a/b") }))[1]).toEqual({
    text: "a/b",
    code: true,
  });
});

test("nothing removed is not said as a count of zero", () => {
  const edit = step({
    kind: "create",
    targets: paths("gen/icons.py"),
    added_lines: 57,
    removed_lines: 0,
  });
  const words = stepWords(edit);
  expect(words.suffix?.text).toBe("+57");
  expect(words.label).toBe("Created gen/icons.py, 57 lines added");
  expect(stepWords({ ...edit, removed_lines: 2 }).suffix?.text).toBe("+57 −2");
});

test("a run of reads and searches is one row, 'Explored 6 files · 2 searches'", () => {
  const read = (...files: string[]) =>
    step({ kind: "read", targets: paths(...files), output: "x" });
  const search = (query: string, over: Partial<Step> = {}) =>
    step({ kind: "search", targets: [{ text: query, scope: "src" }], ...over });
  const merged = mergeSteps([
    read("a.ts", "b.ts"),
    search("x"),
    read("c.ts"),
    read("d.ts", "e.ts", "f.ts"),
    search("y"),
    step({ kind: "run", command: "npm test", target: "npm test" }),
    read("g.ts"),
  ]);
  expect(merged.map(line)).toEqual([
    "Explored 6 files · 2 searches",
    "Ran `npm test`",
    "Read `g.ts`",
  ]);
  expect(merged[0]?.output).toBeUndefined();
  // Opened, it lists what each kind named.
  expect(merged[0]?.explored?.files.map((target) => target.text)).toEqual([
    "a.ts",
    "b.ts",
    "c.ts",
    "d.ts",
    "e.ts",
    "f.ts",
  ]);
  expect(merged[0]?.explored?.searches).toHaveLength(2);
  // One of each is already an exploration; its words count the singular.
  expect(mergeSteps([read("a.ts"), search("x")]).map(line)).toEqual([
    "Explored 1 file · 1 search",
  ]);
  // A failure, a search that found nothing, and a folder listing keep their own rows.
  expect(
    mergeSteps([
      read("a.ts"),
      step({ kind: "read", targets: paths("b.ts"), state: "failed" }),
      search("x", { no_matches: true }),
      read("c.ts"),
      step({ kind: "read", variant: "list", targets: paths("src") }),
    ]).map(line),
  ).toEqual([
    "Read `a.ts`",
    "Read `b.ts` · Failed",
    "Searched for `x` in `src` · No matches",
    "Read `c.ts`",
    "Listed `src`",
  ]);
  // Only reads, or only searches, keep the words they had.
  expect(
    mergeSteps([read("a.ts"), read("b.ts"), read("c.ts")]).map(line),
  ).toEqual(["Read 3 files"]);
});

test("a file step ends in its diffstat, and merged steps add theirs up only when each has one", () => {
  const edit = (file: string, added?: number, removed?: number) =>
    step({
      kind: "edit",
      targets: paths(file),
      ...(added !== undefined && {
        added_lines: added,
        removed_lines: removed,
      }),
    });
  const one = stepWords(edit("src/a.ts", 48, 6));
  expect(one.suffix).toEqual({
    text: "+48 −6",
    outcome: false,
    diffstat: true,
  });
  expect(one.label).toBe("Edited src/a.ts, 48 lines added, 6 removed");
  expect(
    mergeSteps([edit("a.ts", 3, 1), edit("b.ts", 1, 1)]).map(line),
  ).toEqual(["Edited `a.ts` and `b.ts` · +4 −2"]);
  expect(mergeSteps([edit("a.ts", 3, 1), edit("b.ts")]).map(line)).toEqual([
    "Edited `a.ts` and `b.ts`",
  ]);
  // A step that did not finish has no diffstat: its outcome word is the suffix.
  expect(line({ ...edit("a.ts", 3, 1), state: "failed" })).toBe(
    "Edit `a.ts` · Failed",
  );
});

test("steps of the same kind and outcome merge, but commands never do", () => {
  const merged = mergeSteps([
    step({ kind: "read", targets: paths("a.ts"), output: "x" }),
    step({ kind: "read", targets: paths("b.ts", "c.ts") }),
    step({ kind: "read", targets: paths("d.ts"), state: "failed" }),
    step({ kind: "run", command: "npm test" }),
    step({ kind: "run", command: "npm run lint" }),
    step({ kind: "search", targets: paths("x"), no_matches: true }),
    step({ kind: "search", targets: paths("y") }),
  ]);
  expect(merged.map(line)).toEqual([
    "Read 3 files",
    "Read `d.ts` · Failed",
    "Ran `npm test`",
    "Ran `npm run lint`",
    // STATIC-8: a search that found nothing keeps its own row and its words.
    "Searched for `x` · No matches",
    "Searched for `y`",
  ]);
  // A merged row opens to its targets, not to one step's output.
  expect(merged[0]?.output).toBeUndefined();
});

test("the send button reads Send, or Queue while a turn runs, and steers only where it can", () => {
  const idle = chatState({ id: "c1", title: "x" });
  expect(composerControls(idle, "")).toEqual({ send: "send", enabled: false });
  expect(composerControls(idle, "hi")).toEqual({ send: "send", enabled: true });
  const working = chatState({
    id: "c1",
    title: "x",
    activity: "working",
    steering: {
      available: true,
      effect: "Joins after the current tool finishes",
    },
  });
  // Nothing typed: the button still names what Enter would do.
  expect(composerControls(working, " ")).toEqual({
    send: "queue",
    enabled: false,
    queues: false,
    steers: true,
    effect: "Joins after the current tool finishes",
  });
  expect(composerControls(working, "hi")).toMatchObject({
    send: "queue",
    enabled: true,
    queues: true,
    steers: true,
  });
  const noSteer = { ...working, steering: { available: false } };
  expect(composerControls(noSteer, "hi")).toEqual({
    send: "queue",
    enabled: true,
    queues: true,
    effect: "Codex can't steer, so this waits for the turn to end.",
  });
});

test("answers only offer Send, while a message can still queue during Stop", () => {
  const waiting = chatState({ id: "c1", title: "x", activity: "waiting" });
  expect(composerControls(waiting, "hi", true)).toEqual({
    send: "send",
    enabled: true,
  });
  const stopping = { ...waiting, activity: "working" as const, stopping: true };
  expect(composerControls(stopping, "hi", true)).toEqual({
    send: "send",
    enabled: false,
  });
  expect(composerControls(stopping, "hi")).toEqual({
    send: "send",
    enabled: false,
    queues: true,
  });
});

test("the placeholder says what sending will do", () => {
  const idle = chatState({ id: "c1", title: "x" });
  expect(composerPlaceholder(idle, false)).toBe("Message Codex");
  const working = { ...idle, activity: "working" as const };
  expect(composerPlaceholder(working, false)).toBe("Queue for Codex");
  expect(composerPlaceholder(working, true)).toBe("Answer, or pick above");
  expect(composerPlaceholder({ ...working, stopping: true }, false)).toBe(
    "Message Codex",
  );
  expect(
    composerPlaceholder({ ...working, steering: { available: false } }, false),
  ).toBe("Queue for Codex");
  // After Deny, while the turn runs; an ended turn has nothing to redirect.
  expect(composerPlaceholder(working, false, true)).toBe(
    "Tell Codex what to do instead",
  );
  const textOnly = {
    ...working,
    steering: { available: true, images_refused: true },
  };
  expect(composerPlaceholder(textOnly, false, true)).toBe(
    "Tell Codex what to do instead",
  );
  expect(composerPlaceholder(textOnly, false, true, true)).toBe(
    "Queue for Codex",
  );
  expect(composerPlaceholder(textOnly, true, true, true)).toBe(
    "Answer, or pick above",
  );
  expect(composerPlaceholder(idle, false, true, true)).toBe("Message Codex");
});

test("only a problem observed now disables Send; why the last turn stopped does not", () => {
  const withProblem = (problem: ProblemInput) =>
    composerControls(
      chatState({ id: "c1", title: "x", activity: "failed", problem }),
      "hi",
    );
  expect(withProblem({ kind: "not_signed_in" })).toEqual({
    send: "send",
    enabled: false,
  });
  expect(withProblem({ kind: "uncertain_delivery" })).toEqual({
    send: "send",
    enabled: false,
  });
  for (const kind of [
    "usage_limit",
    "not_signed_in",
    "sandbox_unavailable",
    "session_in_use",
  ] as const)
    expect(withProblem({ kind, past: true }), kind).toEqual({
      send: "send",
      enabled: true,
    });
});

test("a past failure is told as the last turn's, with Check again only where a probe can tell", () => {
  const signIn = noticeOf({
    kind: "not_signed_in",
    past: true,
    command: "codex login",
  });
  expect(signIn.body).toMatch(/^The last turn stopped because/);
  expect(signIn.actions).toEqual(["copy-command", "check"]);
  const limit = noticeOf({ kind: "usage_limit", past: true });
  expect(limit.actions).toEqual(["check"]);
  expect(limit.body).toMatch(/last turn/);
  const busy = noticeOf({ kind: "session_in_use", past: true });
  expect(busy.actions).toEqual([]);
  expect(busy.body).toMatch(/last turn/);
  const sandbox = noticeOf({ kind: "sandbox_unavailable", past: true });
  expect(sandbox.actions).toEqual(["help"]);
  expect(sandbox.body).toMatch(/last turn/);
  // Met now, the same kinds keep Check again and say nothing of a last turn.
  const live = noticeOf({ kind: "session_in_use" });
  expect(live.actions).toEqual(["check"]);
  expect(live.body).not.toMatch(/last turn/);
});

test("a usage limit says when it resets, or says that the provider did not", () => {
  const at = new Date(2026, 10, 12, 15, 0).getTime() / 1000;
  const told = noticeOf({
    kind: "usage_limit",
    message: "You've hit your limit.",
    resets_at: at,
  }).body;
  expect(told).toContain("You've hit your limit.");
  expect(told).toContain("It resets on Nov 12 at 3:00 PM.");
  expect(told).not.toContain("didn't say");

  const untold = noticeOf({
    kind: "usage_limit",
    message: "You've hit your limit.",
  }).body;
  expect(untold).toContain("You've hit your limit.");
  expect(untold).toContain("It didn't say when it resets.");
  expect(noticeOf({ kind: "usage_limit" }).body).toContain(
    "It didn't say when it resets.",
  );
});

test("CH-34: a reset time reads in the computer's own clock, as message times do", async () => {
  const at = new Date(2026, 10, 12, 15, 0).getTime() / 1000;
  const day = shortDay(at);
  // A computer set to a 24-hour clock: only the default locale says 15:00.
  const Real = Intl.DateTimeFormat;
  const clock = vi.spyOn(Intl, "DateTimeFormat").mockImplementation(function (
    locale,
    options,
  ) {
    if (!options?.hour) return new Real(locale, options);
    return { format: () => (locale === undefined ? "15:00" : "3:00 PM") };
  } as typeof Intl.DateTimeFormat);
  vi.resetModules(); // formatters are kept once made
  try {
    const { problemNotice: notice } = await import("./model");
    const told = notice(
      hostProblem({ kind: "usage_limit", resets_at: at }, "Codex"),
      "Codex",
    ).body;
    expect(told).toContain(`resets on ${day} at 15:00.`);
  } finally {
    clock.mockRestore();
    vi.resetModules();
  }
});

test("continue after a usage limit formats same-day and other-day times and rejects missing or past resets", () => {
  const now = new Date(2026, 11, 25, 18, 0).getTime();
  const sameDay = new Date(2026, 11, 25, 19, 31).getTime() / 1000;
  const nextDay = new Date(2026, 11, 26, 9, 5).getTime() / 1000;
  const past = new Date(2026, 11, 25, 17, 59).getTime() / 1000;

  expect(
    canScheduleContinue(hostProblem({ kind: "usage_limit" }, "Codex"), now),
  ).toBe(false);
  expect(
    canScheduleContinue(
      hostProblem({ kind: "usage_limit", resets_at: past }, "Codex"),
      now,
    ),
  ).toBe(false);
  expect(
    canScheduleContinue(
      hostProblem({ kind: "usage_limit", resets_at: sameDay }, "Codex"),
      now,
    ),
  ).toBe(true);

  const sameClock = new Date(sameDay * 1000).toLocaleTimeString(undefined, {
    hour: "numeric",
    minute: "2-digit",
  });
  const nextDayClock = `${shortDay(nextDay)} at ${new Date(
    nextDay * 1000,
  ).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}`;
  expect(limitWhenLabel(sameDay, now)).toBe(`at ${sameClock}`);
  expect(continueButtonLabel(sameDay, now)).toBe(`Continue at ${sameClock}`);
  expect(
    scheduledContinueText(new Date(sameDay * 1000).toISOString(), now),
  ).toBe(
    `Continues at ${sameClock}. If ticketd is closed then, it continues when ticketd next starts.`,
  );
  expect(limitWhenLabel(nextDay, now)).toBe(`on ${nextDayClock}`);
  expect(continueButtonLabel(nextDay, now)).toBe(`Continue on ${nextDayClock}`);
  expect(
    scheduledContinueText(new Date(nextDay * 1000).toISOString(), now),
  ).toBe(
    `Continues on ${nextDayClock}. If ticketd is closed then, it continues when ticketd next starts.`,
  );
});

/** The day as the computer's own locale writes it. */
const shortDay = (seconds: number) =>
  new Date(seconds * 1000).toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
  });

test("a refused resend is said first, and the first attempt stays unconfirmed", () => {
  const notice = noticeOf({
    kind: "uncertain_delivery",
    message: "You asked to send it again and Codex did not accept that: busy.",
  });
  expect(notice.body).toMatch(
    /^You asked to send it again and Codex did not accept that: busy\. /,
  );
  expect(notice.body).not.toContain("It hasn't been sent again");
  expect(notice.body).toContain("may still have received the first attempt");
  // It needs the person: the attention tone (CH-35).
  expect(notice.tone).toBe("attention");
  expect(notice.actions).toEqual(["resend", "discard"]);
});

test("times read as now, minutes, hours, Yesterday, then a date", () => {
  const now = new Date(2026, 10, 10, 12, 0).getTime();
  const ago = (minutes: number) =>
    new Date(now - minutes * 60_000).toISOString();
  expect(chatTime(ago(0), now)).toBe("now");
  expect(chatTime(ago(2), now)).toBe("2m");
  expect(chatTime(ago(61), now)).toBe("1h");
  expect(chatTime(ago(60 * 20), now)).toBe("Yesterday");
  expect(chatTime(new Date(2026, 10, 8, 9).toISOString(), now)).toBe("Nov 8");
});

test("every time a Chat says reads the same: seconds, minutes and seconds, then hours and minutes", () => {
  expect(duration(12_000)).toBe("12s");
  expect(duration(134_000)).toBe("2m 14s");
  // A live clock past an hour reads like a finished turn's time, not "64m 0s".
  expect(duration(64 * 60_000)).toBe("1h 4m");
  expect(duration(0)).toBe("1s");
});

test("an uncertain delivery is worded without assuming why", () => {
  const notice = noticeOf({ kind: "uncertain_delivery" });
  expect(notice.body).not.toMatch(/connection dropped/);
  expect(notice.actions).toEqual(["resend", "discard"]);
});

test("a missing folder is told without claiming a restore happened", () => {
  const notice = noticeOf({ kind: "folder_missing", path: "/work/app" });
  expect(notice.body).toBe(
    "`/work/app` wasn't found. Nothing was re-run. Put it back and check again, or pick another folder to keep going here.",
  );
  // L9: a folder moved back is seen without picking another one.
  expect(notice.actions).toEqual(["check", "pick-folder"]);
});

test("a missing ticketd component is a reinstall notice, not an update of the harness", () => {
  const notice = noticeOf(
    {
      kind: "unavailable",
      message: "ticketd's Claude bridge is missing. Reinstall ticketd.",
    },
    "Claude Code",
  );
  expect(notice.title).toBe("Claude Code isn't available");
  expect(notice.body).not.toMatch(/Update it/);
  expect(notice.actions).toEqual(["check"]);
});

const you = (id: string, when: string, steer = false): TranscriptItem => ({
  id,
  at: when,
  kind: "user",
  text: id,
  delivery: "delivered",
  ...(steer && { steer }),
});
const timing = (
  outcome: Extract<TranscriptItem, { kind: "turn" }>["outcome"],
  ended?: string,
): TranscriptItem => ({
  id: "turn:t1",
  at: "2026-11-10T10:00:00Z",
  kind: "turn",
  turn_id: "t1",
  started_at: "2026-11-10T10:00:00Z",
  ...(ended && { ended_at: ended }),
  outcome,
});
const did = (id: string, ...steps: Step[]): TranscriptItem => ({
  id,
  at: "",
  kind: "steps",
  turn_id: "t1",
  steps,
});
const said = (id: string, text = id): TranscriptItem => ({
  id,
  at: "",
  kind: "response",
  text,
  state: "complete",
  turn_id: "t1",
});
const read = (path: string): Step => ({
  kind: "read",
  target: path,
  targets: [{ text: path }],
});
const ran = (command: string, state?: Step["state"]): Step => ({
  kind: "run",
  target: command,
  command,
  ...(state && { state }),
});
const idle = { activity: "idle", problem: null } as const;
const turnsOf = (parts: TranscriptPart[]) =>
  parts.flatMap((part) => (part.kind === "turn" ? [part.turn] : []));
const rowWords = (turn: Turn) =>
  turn.rows.map((row) =>
    row.kind === "step"
      ? stepWords(row.step).label
      : row.kind === "progress"
        ? row.item.text
        : row.kind,
  );

test("a finished turn folds its work under one row and keeps the final response outside", () => {
  const parts = turns(
    [
      you("u1", at),
      timing("completed", "2026-11-10T10:02:13Z"),
      did("s1", read("a.ts")),
      did("s2", read("b.ts")),
      said("r1", "Reading done."),
      did("s3", ran("npm test", "failed")),
      said("r2", "Fixed."),
      {
        id: "rec1",
        at: "",
        kind: "records",
        turn_id: "t1",
        changes: [
          { kind: "update", reference: "T-1", excerpt: "Fixed the limiter" },
        ],
      },
    ],
    idle,
  );
  expect(parts.map((part) => part.kind)).toEqual(["item", "turn"]);
  const [turn] = turnsOf(parts);
  expect(turn?.live).toBe(false);
  expect(turn?.label).toBe("Worked for 2m 13s · 1 failed");
  expect(turn?.final?.text).toBe("Fixed.");
  // Steps merge across the items they came in; records are step rows too.
  expect(rowWords(turn!)).toEqual([
    "Read a.ts and b.ts",
    "Reading done.",
    "Run npm test, Failed",
    "record",
  ]);
});

test("a response is final only when no step follows it", () => {
  const [turn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:00:30Z"),
        said("r1"),
        did("s1", read("a.ts")),
      ],
      idle,
    ),
  );
  expect(turn?.final).toBeUndefined();
  expect(rowWords(turn!)).toEqual(["r1", "Read a.ts"]);
});

test("a steer starts a new segment that continues the turn", () => {
  const segments = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:02:13Z"),
        did("s1", read("a.ts")),
        you("u2", "2026-11-10T10:01:25Z", true),
        did("s2", read("b.ts")),
        said("r1"),
      ],
      idle,
    ),
  );
  expect(segments.map((turn) => turn.label)).toEqual([
    "Worked for 1m 25s",
    "Continued for 48s",
  ]);
});

test.each([
  { path: "src/dates.ts", folder: null, expected: "1 failed, then passed" },
  {
    path: "src/dates.test.ts",
    folder: null,
    expected: "1 failed, then passed after a test changed",
  },
  { path: "src/dates.test.ts", folder: "other-checkout", expected: "1 failed" },
])(
  "a retry after editing $path in folder $folder reports $expected",
  ({ path, folder, expected }) => {
    const [turn] = turnsOf(
      turns(
        [
          you("u1", at),
          timing("completed", "2026-11-10T10:02:13Z"),
          did("s1", ran("npm test", "failed")),
          did("s2", { kind: "edit", target: path, targets: [{ text: path }] }),
          did("s3", { ...ran("npm test", "done"), folder }),
        ],
        idle,
      ),
    );
    expect(turn?.label).toBe(`Worked for 2m 13s · ${expected}`);
  },
);

test("a successful retry after a steer settles the same Turn's earlier failure", () => {
  const segments = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:02:13Z"),
        did("s1", ran("npm test", "failed")),
        you("u2", "2026-11-10T10:01:25Z", true),
        did("s2", ran("npm test", "done")),
      ],
      idle,
    ),
  );
  expect(segments[0]?.label).toBe("Worked for 1m 25s · 1 failed, then passed");
  expect(segments[0]?.checks).toBeUndefined();
  expect(segments[1]?.checks?.checks.map(({ status }) => status)).toEqual([
    "Passed",
  ]);
});

test.each([
  ["pytest -v", "Failed"],
  ["cargo test -v", "Failed"],
  ["cargo clippy", "Failed"],
  ["go test ./...", "Failed"],
  ["pytest --version", undefined],
  ["cargo test --help", undefined],
  ["go test -list .", undefined],
  ["pytest | tee status.log", undefined],
])(
  "a Turn records %s as %s only when the command ran a check",
  (command, status) => {
    const [turn] = turnsOf(
      turns([you("u1", at), did("s1", ran(command, "failed"))], idle),
    );
    expect(turn?.checks?.checks.map((result) => result.status)).toEqual(
      status ? [status] : [],
    );
  },
);

test.each([
  ["src/dates.test.ts", "1 failed, then passed after a test changed"],
  ["src/dates.ts", "1 failed, then passed"],
])(
  "repeated failures around an edit to %s report one recovery",
  (path, expected) => {
    const [turn] = turnsOf(
      turns(
        [
          you("u1", at),
          did("s1", ran("npm test", "failed")),
          did("s2", { kind: "edit", target: path, targets: [{ text: path }] }),
          did("s3", ran("npm test", "failed")),
          did("s4", ran("npm test", "done")),
        ],
        idle,
      ),
    );
    expect(turn?.label).toBe(`Worked · ${expected}`);
  },
);

test("each segment's receipt says its own changes, with none said in two", () => {
  const status = (from: string, to: string) => ({
    kind: "status" as const,
    reference: "T-12",
    title: "Demo",
    from,
    to,
  });
  const update = { kind: "update" as const, reference: "T-12", excerpt: "Hi" };
  // The host nets each segment on its own: a steer starts the next one.
  const records = (
    id: string,
    changes: RecordChange[],
    net: RecordChange[],
  ): TranscriptItem => ({
    id,
    at,
    kind: "records",
    turn_id: "t1",
    changes,
    net,
  });
  const segments = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:02:13Z"),
        records(
          "c1",
          [status("Todo", "In progress"), update],
          [status("Todo", "In progress"), update],
        ),
        you("u2", "2026-11-10T10:01:25Z", true),
        records(
          "c2",
          [status("In progress", "In review")],
          [status("In progress", "In review")],
        ),
      ],
      idle,
    ),
  );
  expect(segments.map((turn) => turn.changes)).toEqual([
    [
      { ...status("Todo", "In progress"), gone: null },
      { ...update, gone: null },
    ],
    [{ ...status("In progress", "In review"), gone: null }],
  ]);
});

test("a stopped turn names how it ended, counts what did not finish, and keeps its marker below", () => {
  const [turn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("stopped", "2026-11-10T10:00:40Z"),
        did("s1", ran("npm run db:migrate", "running")),
        { id: "t1", at: "", kind: "marker", reason: "stopped", turn_id: "t1" },
      ],
      idle,
    ),
  );
  expect(turn?.label).toBe("Stopped after 40s · 1 not finished");
  expect(turn?.marker?.reason).toBe("stopped");
  // A step still running when its turn ended did not finish.
  expect(rowWords(turn!)).toEqual(["Run npm run db:migrate, Not finished"]);
});

test("a usage limit ends a turn as a stop, and a quit says how to go on", () => {
  const ended = (reason: "failed" | "quit", message?: string) =>
    turnsOf(
      turns(
        [
          you("u1", at),
          timing(reason, "2026-11-10T10:00:40Z"),
          did("s1", ran("npm test", "done")),
          { id: "t1", at: "", kind: "marker", reason, turn_id: "t1", message },
        ],
        chatState({
          id: "c1",
          title: "Limiter",
          problem: reason === "failed" ? { kind: "usage_limit" } : null,
        }),
      ),
    )[0]!;
  // The marker says it was the limit, whatever the provider's words are.
  const worded = turnsOf(
    turns(
      [
        you("u1", at),
        timing("failed", "2026-11-10T10:00:40Z"),
        did("s1", ran("npm test", "done")),
        {
          id: "t1",
          at: "",
          kind: "marker",
          reason: "failed",
          turn_id: "t1",
          message: "Try again later.",
          usage_limit: true,
        },
      ],
      chatState({
        id: "c1",
        title: "Limiter",
        problem: { kind: "usage_limit" },
      }),
    ),
  )[0]!;
  expect(worded.label).toBe("Stopped after 40s");
  const limit = ended("failed");
  expect(limit.label).toBe("Stopped after 40s");
  expect(markerText(limit.marker!, "Codex", false)).toBe(
    "Stopped at your usage limit. Edits already made are kept.",
  );
  expect(markerText(ended("quit").marker!, "Codex", false)).toBe(
    "Stopped when ticketd quit. Edits already made are kept. Send a message to go on.",
  );
});

test("a Chats row names the step while it stops, and when a usage limit ends", () => {
  const now = new Date(2026, 10, 10, 10, 0).getTime();
  const status = {
    rank: "working",
    word: "Stopping",
    detail: null,
  } as ChatStatus;
  expect(
    rowStatus({ status, current_step: "Running npm test" }, now),
  ).toMatchObject({ word: "Stopping", detail: "Running npm test" });
  const failed = { rank: "failed", word: "Failed", detail: "x" } as ChatStatus;
  const resets = new Date(2026, 10, 10, 11, 54).getTime() / 1000;
  const held = rowStatus({ status: failed, limit_resets_at: resets }, now);
  expect(held.word).toMatch(/^Limit until 11:54/);
  expect(held.detail).toBeNull();
  // Once it has reset, the row says how the Chat ended again.
  expect(
    rowStatus({ status: failed, limit_resets_at: resets }, resets * 1000 + 1),
  ).toBe(failed);
});

test("linked records list tickets by status first, and fold after six", () => {
  const ticket = (id: string, status: string): LinkedRecord => ({
    kind: "ticket",
    id,
    reference: id,
    title: id,
    status,
  });
  const links = [
    { kind: "plan", id: "p", title: "p" } as const,
    ticket("a", "Done"),
    ticket("b", "Done"),
    ticket("c", "Todo"),
    ticket("d", "In progress"),
    { kind: "document", id: "doc", title: "doc" } as const,
  ];
  // The Chat's own ticket stays first whatever its status.
  expect(orderedLinks(links).map((link) => link.id)).toEqual([
    "a",
    "d",
    "c",
    "b",
    "doc",
    "p",
  ]);
  const many = (count: number) =>
    Array.from({ length: count }, (_, n) => ticket(`t${n}`, "Todo"));
  expect(firstLinks(many(7), false)).toHaveLength(7);
  expect(firstLinks(many(26), false)).toHaveLength(6);
  expect(firstLinks(many(26), true)).toHaveLength(26);
});

test("an unconfirmed stop stays open, says so, and running rows read Not confirmed", () => {
  const [turn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("active"),
        did("s1", ran("npm run db:migrate", "running")),
      ],
      {
        activity: "working",
        problem: hostProblem({ kind: "stop_unconfirmed" }, "Codex"),
      },
      Date.parse("2026-11-10T10:00:40Z"),
    ),
  );
  expect(turn?.live).toBe(false);
  expect(turn?.unconfirmed).toBe(true);
  // Its own outcome is not counted again.
  expect(turn?.label).toBe("Stop not confirmed after 40s");
  expect(rowWords(turn!)).toEqual(["Run npm run db:migrate, Not confirmed"]);
});

test("a running turn shows its rows as they come, with nothing folded", () => {
  const [turn] = turnsOf(
    turns(
      [you("u1", at), timing("active"), did("s1", ran("npm test", "running"))],
      { activity: "working", problem: null },
    ),
  );
  expect(turn?.live).toBe(true);
  expect(rowWords(turn!)).toEqual(["Running npm test"]);
});

test("an answered approval folds into the step the host says it answered, never the next one; questions and expiries keep receipt rows", () => {
  const request = {
    at: "",
    kind: "request",
    turn_id: "t1",
    title: "Codex asked",
    options: [] as never[],
    free_text: false,
  } as const;
  const [turn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:00:10Z"),
        {
          ...request,
          id: "q1",
          request: "approval",
          subject: "npm test",
          state: "answered",
          outcome: "You allowed this for this session",
          folded: true,
        },
        did("s0", {
          ...ran("npm test"),
          decision: "You allowed this for this session",
        }),
        did("s1", ran("npm run lint")),
        {
          ...request,
          id: "q2",
          request: "question",
          subject: "Fail open?",
          state: "answered",
          answer: "Fail open",
        },
        {
          ...request,
          id: "q3",
          request: "approval",
          subject: "rm -rf dist",
          state: "expired",
        },
      ],
      idle,
    ),
  );
  expect(turn?.rows).toMatchObject([
    { kind: "step", decision: "You allowed this for this session" },
    { kind: "step" },
    { kind: "receipt", kept: true },
    { kind: "receipt", kept: true },
  ]);
  // The step after the decided one is not the one it answered.
  expect(turn?.rows[1]).not.toHaveProperty("decision");
  expect(
    turn?.rows.map((row) => row.kind === "receipt" && receiptLine(row.item)),
  ).toEqual([false, false, "Answered · Fail open", "Expired · rm -rf dist"]);
});

test("older history with no timing reads without a duration", () => {
  const [turn] = turnsOf(
    turns([you("u1", at), did("s1", read("a.ts")), said("r1")], idle),
  );
  expect(turn?.label).toBe("Worked");
  expect(turn?.final?.id).toBe("r1");
});

test("the New marker goes above the first item after the last one seen, never your own message", () => {
  const items = [
    you("u1", at),
    said("r1"),
    you("u2", at),
    timing("active"),
    did("s1", read("a.ts")),
  ];
  expect(firstNew(items, "r1")).toBe("s1");
  expect(firstNew(items, "s1")).toBeUndefined();
  expect(firstNew(items, undefined)).toBeUndefined();
});

test("an unseen Chat opened for the first time marks its last ended turn New", () => {
  const items = [
    you("u1", at),
    timing("completed", "2026-11-10T10:00:30Z"),
    said("r1"),
  ];
  expect(unseenFrom(items)).toBe("r1");
  expect(unseenFrom([you("u1", at), timing("active")])).toBeUndefined();
});

test("a stop that was not confirmed is one notice, and Stop itself is the retry", () => {
  expect(noticeOf({ kind: "stop_unconfirmed" })).toEqual({
    tone: "neutral",
    title: "Stop not confirmed",
    body: "ticketd asked Codex to stop and got no answer. It may still be running and changing files. Nothing new is sent until it stops.",
    actions: ["stop"],
  });
});

test("LIVE-4: a ticketd call reads as a sentence in the step's tense, records by their titles", () => {
  const calls = [
    {
      verb: "set",
      words: [{ text: "T-MP4", code: true }, { text: "to In progress" }],
    },
    {
      verb: "post",
      words: [{ text: "an update on" }, { text: "T-MP4", code: true }],
    },
  ] as const;
  const ticketd = (state: Step["state"]) =>
    step({
      kind: "run",
      target: "ticketd change T-MP4; ticketd activity add T-MP4",
      command: "T=/x/ticketd; $T change T-MP4; $T activity add T-MP4",
      ticketd: calls.map((call) => ({ ...call, words: [...call.words] })),
      ...(state && { state }),
    });
  expect(stepWords(ticketd("done")).label).toBe(
    "Set T-MP4 to In progress, then posted an update on it",
  );
  expect(stepWords(ticketd("running")).label).toBe(
    "Setting T-MP4 to In progress, then posting an update on it",
  );
  // LIVE2-1: one sentence per call, a repeated verb said once, any other call as its words.
  const compound = step({
    kind: "run",
    target:
      "ticketd show T-MP4; ticketd show T-MP5; ticketd change T-MP4 --status Done; ticketd workspace",
    ticketd: [
      { verb: "read", words: [{ text: "T-MP4", code: true }] },
      { verb: "read", words: [{ text: "T-MP5", code: true }] },
      {
        verb: "set",
        words: [{ text: "T-MP4", code: true }, { text: "to Done" }],
      },
      { verb: "run", words: [{ text: "ticketd workspace", code: true }] },
    ],
  });
  expect(stepWords(compound).label).toBe(
    "Read T-MP4 and T-MP5, then set T-MP4 to Done, then ran ticketd workspace",
  );
  const project = step({
    kind: "run",
    target: "ticketd project show f33fa8f7-0c7f",
    ticketd: [
      {
        verb: "read",
        words: [
          { text: "Project" },
          { text: "f33fa8f7-0c7f", record: "project" },
        ],
      },
    ],
  });
  expect(stepWords(project, () => "Verify Project").label).toBe(
    "Read Project Verify Project",
  );
  // A record the view does not know reads by its short id.
  expect(stepWords(project).label).toBe("Read Project f33fa8f7");
  // Anything else shows the command as the host shortened it.
  expect(
    stepWords(
      step({
        kind: "run",
        target: "ticketd skills install",
        command: "/x/ticketd skills install",
      }),
    ).label,
  ).toBe("Ran ticketd skills install");
});

test("LIVE-8: Worked for leaves out the time spent waiting on you, and says the wait", () => {
  const asked = (id: string, from: string, to: string): TranscriptItem => ({
    id,
    at: from,
    resolved_at: to,
    kind: "request",
    turn_id: "t1",
    request: "approval",
    title: "Codex asked to run",
    options: [],
    free_text: false,
    state: "answered",
    folded: true,
  });
  const [turn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:03:30Z"),
        did("s1", read("a.ts")),
        asked("q1", "2026-11-10T10:00:20Z", "2026-11-10T10:02:20Z"),
        // Asked at the same time: counted once.
        asked("q2", "2026-11-10T10:01:00Z", "2026-11-10T10:02:50Z"),
        said("r1"),
      ],
      idle,
    ),
  );
  expect(turn?.label).toBe("Worked for 1m · waited 2m 30s");
  // LIVE2-8: the live "Working for" leaves the same wait out while the turn runs.
  const items = [
    asked("q1", "2026-11-10T10:00:20Z", "2026-11-10T10:02:20Z"),
    asked("q2", "2026-11-10T10:01:00Z", "2026-11-10T10:02:50Z"),
  ];
  expect(
    workedFor(
      items,
      "2026-11-10T10:00:00Z",
      Date.parse("2026-11-10T10:03:30Z"),
    ),
  ).toBe(60_000);
  // A request still pending is time waiting, up to now.
  const pending = { ...items[0]!, state: "pending", resolved_at: undefined };
  expect(
    workedFor(
      [pending as TranscriptItem],
      "2026-11-10T10:00:00Z",
      Date.parse("2026-11-10T10:01:20Z"),
    ),
  ).toBe(20_000);
});

test("LIVE-9: the harness's warnings fold as one line per turn; a step waiting on approval has no row", () => {
  const warning = (id: string): TranscriptItem => ({
    id,
    at: "",
    kind: "marker",
    reason: "warning",
    message: `Codex could not start the MCP server ${id}`,
  });
  const [turn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:00:30Z"),
        warning("w1"),
        did("s1", read("a.ts")),
        warning("w2"),
        did("s2", { ...ran("npm test", "running"), awaiting: true }),
        said("r1"),
      ],
      idle,
    ),
  );
  expect(turn?.rows.map((row) => row.kind)).toEqual(["warnings", "step"]);
  expect(turn?.rows[0]).toMatchObject({ items: [{ id: "w1" }, { id: "w2" }] });
  expect(turn?.rows[0]?.kept).toBeFalsy();
});

test("streaming into the latest turn leaves every earlier turn the same object", () => {
  const inTurn = (turnId: string, item: TranscriptItem): TranscriptItem => ({
    ...item,
    turn_id: turnId,
  });
  const items: TranscriptItem[] = [
    you("u1", at),
    inTurn("t1", did("s1", read("a.ts"))),
    inTurn("t1", said("r1", "Done.")),
    you("u2", at),
    inTurn("t2", did("s2", read("b.ts"))),
    {
      id: "r2",
      at: "",
      kind: "response",
      text: "Wor",
      state: "streaming",
      turn_id: "t2",
    },
  ];
  const working = { activity: "working", problem: null } as const;
  const before = turnsOf(turns(items, working));
  const streamed = applyChange(
    { chat: chatState({ id: "c1", title: "Limiter" }), items, cursor: 1 },
    { seq: 2, kind: "text", item_id: "r2", text: "king" },
  );
  if (streamed === "resync") throw new Error("expected the change to apply");
  const after = turnsOf(turns(streamed.items, working));
  expect(after).toHaveLength(2);
  expect(after[0]).toBe(before[0]);
  expect(after[1]).not.toBe(before[1]);
  expect(after[1]?.rows.at(-1)).toMatchObject({ item: { text: "Working" } });
});

test("a response with more steps after it is a progress note, never the final answer", () => {
  const [turn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:00:30Z"),
        said("r1", "Looking at the limiter."),
        did("s1", read("a.ts")),
        said("r2", "Added the limiter."),
      ],
      idle,
    ),
  );
  expect(turn?.final?.id).toBe("r2");
  expect(turn?.rows.map((row) => row.kind)).toEqual(["progress", "step"]);
  expect(turn?.rows[0]).toMatchObject({ item: { id: "r1" } });
});

test("adjacent responses with no steps between them merge into one final response", () => {
  const [askQuestionTurn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:00:30Z"),
        said("r1", "Here are the tradeoffs."),
        did("s-hidden"),
        said("r2", "\nWhich option?\n- [1] Alpha\n- [2] Beta\n"),
      ],
      idle,
    ),
  );
  expect(askQuestionTurn?.final?.id).toBe("r1");
  expect(askQuestionTurn?.final?.text).toBe(
    "Here are the tradeoffs.\n\nWhich option?\n- [1] Alpha\n- [2] Beta\n",
  );
  expect(askQuestionTurn?.rows).toEqual([]);

  const [thoughtSplitTurn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:00:30Z"),
        did("s1", read("a.ts")),
        said("r1", "### Research\n\nFindings."),
        said("r2", "\n\nTypecheck passed."),
      ],
      idle,
    ),
  );
  expect(thoughtSplitTurn?.final?.text).toBe(
    "### Research\n\nFindings.\n\nTypecheck passed.",
  );
  expect(thoughtSplitTurn?.rows.map((row) => row.kind)).toEqual(["step"]);
});

test("while a turn runs every response in it is a progress note", () => {
  const [turn] = turnsOf(
    turns(
      [you("u1", at), timing("active"), did("s1", read("a.ts")), said("r1")],
      { activity: "working", problem: null },
    ),
  );
  expect(turn?.final).toBeUndefined();
  expect(turn?.rows.map((row) => row.kind)).toEqual(["step", "progress"]);
});

test("a turn says when it started and ended", () => {
  const [turn] = turnsOf(
    turns(
      [you("u1", at), timing("completed", "2026-11-10T10:02:13Z"), said("r1")],
      idle,
    ),
  );
  expect(turn).toMatchObject({
    started: "2026-11-10T10:00:00Z",
    ended: "2026-11-10T10:02:13Z",
  });
  const [steered] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:02:13Z"),
        did("s1", read("a.ts")),
        you("u2", "2026-11-10T10:01:25Z", true),
        said("r1"),
      ],
      idle,
    ),
  ).slice(1);
  // A segment after a steer starts at the steer.
  expect(steered?.started).toBe("2026-11-10T10:01:25Z");
});

test("a turn's time reads as a clock today, Yesterday with a clock, then the day", () => {
  const now = new Date(2026, 10, 26, 9, 0).getTime();
  const local = (day: number, hour: number, minute: number) =>
    new Date(2026, 10, day, hour, minute);
  const clock = (date: Date) =>
    date.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  const today = local(26, 8, 5);
  expect(turnClock(today.toISOString(), now)).toBe(clock(today));
  const yesterday = local(25, 18, 40);
  expect(turnClock(yesterday.toISOString(), now)).toBe(
    `Yesterday ${clock(yesterday)}`,
  );
  expect(turnClock(local(24, 14, 3).toISOString(), now)).toBe(
    new Date(2026, 10, 24).toLocaleDateString(undefined, {
      month: "short",
      day: "numeric",
    }),
  );
  expect(turnClock("not a time", now)).toBe("");
});

test("Yesterday is the previous calendar day, even across a daylight-saving change", () => {
  const zone = process.env.TZ;
  process.env.TZ = "America/New_York";
  try {
    // 00:30 on March 9, 2026: the clocks went forward on March 8, so 24 hours
    // earlier is still March 7.
    const now = new Date(2026, 2, 9, 0, 30).getTime();
    const march8 = new Date(2026, 2, 8, 12, 0);
    const march7 = new Date(2026, 2, 7, 23, 45);
    expect(turnClock(march8.toISOString(), now)).toMatch(/^Yesterday /);
    expect(turnClock(march7.toISOString(), now)).not.toMatch(/^Yesterday/);
    expect(chatTime(march8.toISOString(), now)).toBe("Yesterday");
    expect(chatTime(march7.toISOString(), now)).not.toBe("Yesterday");
  } finally {
    if (zone === undefined) delete process.env.TZ;
    else process.env.TZ = zone;
  }
});

test("a turn's exact start and end are one sentence for its tooltip", () => {
  const start = new Date(2026, 10, 24, 14, 3);
  const sameDay = new Date(2026, 10, 24, 14, 12);
  const nextDay = new Date(2026, 10, 25, 9, 30);
  const clock = (date: Date) =>
    date.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  const day = (date: Date, year = false) =>
    date.toLocaleDateString(undefined, {
      month: "short",
      day: "numeric",
      ...(year && { year: "numeric" }),
    });
  const full = (date: Date, year = false) =>
    `${day(date, year)}, ${clock(date)}`;
  // This year: month, day and time, with no year.
  vi.useFakeTimers({ now: new Date(2026, 10, 26, 12, 0), toFake: ["Date"] });
  try {
    expect(turnSpanText(start.toISOString(), sameDay.toISOString())).toBe(
      `Started ${full(start)} · Ended ${clock(sameDay)}`,
    );
    expect(turnSpanText(start.toISOString(), nextDay.toISOString())).toBe(
      `Started ${full(start)} · Ended ${full(nextDay)}`,
    );
    // A turn that has not ended says only when it started.
    expect(turnSpanText(start.toISOString(), undefined)).toBe(
      `Started ${full(start)}`,
    );
    expect(full(start)).not.toContain("2026");
    // Another year says it.
    const old = new Date(2025, 11, 30, 23, 50);
    const later = new Date(2026, 0, 2, 8, 5);
    expect(turnSpanText(old.toISOString(), later.toISOString())).toBe(
      `Started ${full(old, true)} · Ended ${full(later)}`,
    );
    expect(full(old, true)).toContain("2025");
  } finally {
    vi.useRealTimers();
  }
});

/** The turn's stretches and notes as `label` words: a note by its text, a stretch by its summary. */
const storyOf = (turn: Turn | undefined) =>
  turn?.blocks.map((block) =>
    block.kind === "stretch"
      ? `[${block.label}]`
      : block.kind === "progress"
        ? block.item.text
        : block.kind,
  );
const search = (query: string): Step => ({
  kind: "search",
  target: query,
  targets: [{ text: query }],
});
const edit = (path: string): Step => ({
  kind: "edit",
  target: path,
  targets: [{ text: path }],
});
const live = { activity: "working", problem: null } as const;

test("steps before the first note, between two notes and after the last each form a stretch", () => {
  const [turn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("active"),
        did("s1", read("a.ts")),
        said("n1", "Reading the limiter."),
        did("s2", ran("npm test")),
        did("s3", ran("npm run lint")),
        said("n2", "Tests pass."),
        did("s4", edit("b.ts")),
      ],
      live,
    ),
  );
  expect(storyOf(turn)).toEqual([
    "[Read 1 file]",
    "Reading the limiter.",
    "[Ran 2 commands]",
    "Tests pass.",
    "[Edited 1 file]",
  ]);
  // Only the stretch after the newest note is still going on.
  expect(
    turn?.blocks.flatMap((block) =>
      block.kind === "stretch" ? [block.ongoing] : [],
    ),
  ).toEqual([false, false, true]);
});

test("a stretch is done once a note follows it, or its turn has ended", () => {
  const [running] = turnsOf(
    turns([you("u1", at), timing("active"), did("s1", read("a.ts"))], live),
  );
  expect(running?.blocks[0]).toMatchObject({ kind: "stretch", ongoing: true });
  const [noted] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("active"),
        did("s1", read("a.ts")),
        said("n1", "Reading."),
      ],
      live,
    ),
  );
  expect(noted?.blocks[0]).toMatchObject({ kind: "stretch", ongoing: false });
  const [ended] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:00:30Z"),
        did("s1", read("a.ts")),
        said("r1", "Done."),
      ],
      idle,
    ),
  );
  expect(ended?.blocks[0]).toMatchObject({ kind: "stretch", ongoing: false });
});

test("a harness that writes no progress notes gets one stretch for the turn", () => {
  const [turn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:00:30Z"),
        did("s1", read("a.ts"), ran("npm test")),
        did("s2", edit("b.ts")),
        said("r1", "Done."),
      ],
      idle,
    ),
  );
  expect(storyOf(turn)).toEqual([
    "[Read 1 file, ran 1 command and edited 1 file]",
  ]);
});

test("a receipt or note the turn keeps ends the stretch before it", () => {
  const [turn] = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:00:30Z"),
        did("s1", read("a.ts")),
        {
          id: "q1",
          at,
          kind: "request",
          state: "answered",
          turn_id: "t1",
        } as unknown as TranscriptItem,
        did("s2", ran("npm test")),
        said("r1", "Done."),
      ],
      idle,
    ),
  );
  expect(storyOf(turn)).toEqual([
    "[Read 1 file]",
    "receipt",
    "[Ran 1 command]",
  ]);
});

test("a stretch is worded by what its steps did, in the order they began", () => {
  const words = (...steps: Step[]) => {
    const [turn] = turnsOf(
      turns(
        [
          you("u1", at),
          timing("completed", "2026-11-10T10:00:30Z"),
          did("s1", ...steps),
          said("r1", "Done."),
        ],
        idle,
      ),
    );
    return (turn?.blocks[0] as { label: string }).label;
  };
  expect(words(read("a.ts"), read("b.ts"), read("c.ts"))).toBe("Read 3 files");
  // The same file twice is one file.
  expect(words(read("a.ts"), ran("ls"), read("a.ts"))).toBe(
    "Read 1 file and ran 1 command",
  );
  expect(words(ran("ls"), edit("a.ts"), edit("b.ts"))).toBe(
    "Ran 1 command and edited 2 files",
  );
  // Reads and searches alone are exploring, as the merged row says it.
  expect(words(read("a.ts"), search("limiter"), read("b.ts"))).toBe(
    "Explored 2 files · 1 search",
  );
  expect(words(read("a.ts"), search("x"), search("y"), ran("ls"))).toBe(
    "Read 1 file, searched 2 times and ran 1 command",
  );
  // Past three parts the rest are counted.
  expect(
    words(
      read("a.ts"),
      ran("ls"),
      edit("a.ts"),
      { kind: "create", target: "n.ts", targets: [{ text: "n.ts" }] },
      { kind: "delete", target: "o.ts", targets: [{ text: "o.ts" }] },
    ),
  ).toBe("Read 1 file, ran 1 command and edited 1 file · 2 more");
});

test("a stretch says what changed in ticketd and how many steps failed", () => {
  const set = (reference: string): Step => ({
    ...ran(`ticketd change ${reference}`),
    ticketd: [{ verb: "set", words: [{ text: reference, code: true }] }],
  });
  const words = (...steps: Step[]) => {
    const [turn] = turnsOf(
      turns(
        [
          you("u1", at),
          timing("completed", "2026-11-10T10:00:30Z"),
          did("s1", ...steps),
          said("r1", "Done."),
        ],
        idle,
      ),
    );
    return (turn?.blocks[0] as { label: string }).label;
  };
  expect(words(set("T-12"))).toBe("Changed T-12");
  expect(words(set("T-12"), set("T-12"))).toBe("Changed T-12");
  expect(words(set("T-12"), set("T-13"))).toBe("Changed 2 records");
  // A call that names no record is a command like any other.
  expect(
    words({
      ...ran("ticketd attachment destination"),
      ticketd: [
        {
          verb: "set",
          words: [{ text: "attachment destination", code: true }],
        },
      ],
    }),
  ).toBe("Ran 1 command");
  // A ticketd step is one row and counts once, however many calls it holds.
  const lookups = (): Step => ({
    ...ran("ticketd help; ticketd workspace; ticketd skills"),
    ticketd: [
      { verb: "run", words: [{ text: "ticketd help", code: true }] },
      { verb: "run", words: [{ text: "ticketd workspace", code: true }] },
      { verb: "read", words: [{ text: "ticketd skills", code: true }] },
    ],
  });
  expect(words(lookups(), ran("ls"))).toBe("Ran 2 commands");
  // One that names a record counts for that record, not as a command too.
  expect(
    words({
      ...lookups(),
      ticketd: [
        { verb: "set", words: [{ text: "T-12", code: true }] },
        { verb: "run", words: [{ text: "ticketd workspace", code: true }] },
      ],
    }),
  ).toBe("Changed T-12");
  expect(words(ran("ls"), ran("npm test", "failed"))).toBe(
    "Ran 2 commands · 1 failed",
  );
  expect(words(ran("a", "failed"), ran("b", "failed"), edit("c.ts"))).toBe(
    "Ran 2 commands and edited 1 file · 2 failed",
  );
});

test("two adjacent steps that each started a background task keep a row each", () => {
  const monitor = (): Step => ({ kind: "other", target: "Monitor" });
  const items = [
    you("u1", at),
    timing("completed", "2026-11-10T10:02:13Z"),
    did("m1", monitor()),
    did("m2", monitor()),
    said("r1", "Watching both."),
  ];
  const rows = (tasks: { tool_id: string }[]) =>
    turnsOf(
      turns(items, {
        ...idle,
        background_tasks: tasks as never,
      }),
    )[0]!.rows.filter((row) => row.kind === "step");
  expect(rows([])).toHaveLength(1);
  const both = rows([{ tool_id: "m1" }, { tool_id: "m2" }]);
  expect(both.map((row) => row.kind === "step" && row.step.toolId)).toEqual([
    "m1",
    "m2",
  ]);
});

test("a step that started a background task does not merge with the step after it", () => {
  const monitor = (): Step => ({ kind: "other", target: "Monitor" });
  const rows = turnsOf(
    turns(
      [
        you("u1", at),
        timing("completed", "2026-11-10T10:02:13Z"),
        did("m1", monitor()),
        did("m2", monitor()),
        said("r1", "Watching."),
      ],
      { ...idle, background_tasks: [{ tool_id: "m1" }] as never },
    ),
  )[0]!.rows.filter((row) => row.kind === "step");
  expect(rows.map((row) => row.kind === "step" && row.step.toolId)).toEqual([
    "m1",
    "m2",
  ]);
});

test("the empty-box steer skips a queued command, which starts a turn of its own", () => {
  const working = chatState({
    id: "c1",
    title: "x",
    activity: "working",
    steering: { available: true },
    queue: [
      { id: "q1", text: "  /compact" },
      { id: "q2", text: "keep going" },
    ],
  });
  expect(steerableQueued(working)?.id).toBe("q2");
  expect(
    steerableQueued({ ...working, queue: [working.queue[0]!] }),
  ).toBeUndefined();
});

test("subAgentSecondLine covers working, waiting, finished, failed, stopped, and lost states", () => {
  const baseRecord = {
    runs: 1,
    steps_count: 3,
    files_changed: 1,
    current_step: undefined,
    result: undefined,
    detail: undefined,
  };
  const run = (
    status: "running" | "completed" | "failed" | "stopped" | "lost",
    extra: { run?: number; detail?: string } = {},
  ) => ({
    status,
    run: extra.run ?? 1,
    detail: extra.detail,
  });

  // Working: current step, else "Starting…"
  expect(
    subAgentSecondLine(
      run("running"),
      { ...baseRecord, current_step: "Reading src/api/limit.ts" },
      {},
    ),
  ).toEqual({ text: "Reading src/api/limit.ts" });
  expect(subAgentSecondLine(run("running"), baseRecord, {})).toEqual({
    text: "Starting…",
  });

  // Needs you: approval or answer, including nested waiting
  expect(
    subAgentSecondLine(
      run("running"),
      { ...baseRecord, current_step: "Running npm test" },
      { needsApproval: true },
    ),
  ).toEqual({ text: "Needs your approval", tone: "attention" });
  expect(
    subAgentSecondLine(
      run("completed"),
      { ...baseRecord, result: "Done." },
      { needsReply: true },
    ),
  ).toEqual({ text: "Needs your answer", tone: "attention" });

  // Finished: first sentence of Markdown result, else steps and files
  expect(
    subAgentSecondLine(
      run("completed"),
      {
        ...baseRecord,
        result:
          "Found **one bypass** in `src/api/rate-limit.ts`. More details follow.",
      },
      {},
    ),
  ).toEqual({ text: "Found one bypass in src/api/rate-limit.ts." });
  expect(
    subAgentSecondLine(run("completed"), { ...baseRecord, result: "   " }, {}),
  ).toEqual({ text: "3 steps · 1 file changed" });

  // Failed: item detail > latest record detail > "Failed", in error tone
  expect(
    subAgentSecondLine(
      run("failed", { run: 1, detail: "Older run crashed." }),
      { ...baseRecord, runs: 2, detail: "Latest reason." },
      {},
    ),
  ).toEqual({ text: "Older run crashed.", tone: "error" });
  expect(
    subAgentSecondLine(
      run("failed"),
      { ...baseRecord, detail: "  The usage limit was reached.  " },
      {},
    ),
  ).toEqual({ text: "The usage limit was reached.", tone: "error" });
  expect(
    subAgentSecondLine(run("failed"), { ...baseRecord, detail: null }, {}),
  ).toEqual({ text: "Failed", tone: "error" });

  // Stopped & contact lost: existing steps and files wording
  expect(subAgentSecondLine(run("stopped"), baseRecord, {})).toEqual({
    text: "3 steps · 1 file changed",
  });
  expect(
    subAgentSecondLine(run("lost"), { ...baseRecord, runs: 2 }, {}),
  ).toEqual({ text: undefined });
  expect(
    subAgentSecondLine(run("lost", { run: 2 }), { ...baseRecord, runs: 2 }, {}),
  ).toEqual({ text: "3 steps · 1 file changed · across 2 runs" });
});

test("finished turn exposes summaryLabel and summarySpan without failed-step counts, and sub_agent rows stay unkept while splitting stretches", () => {
  const parts = turns(
    [
      you("u1", at),
      timing("completed", "2026-11-10T10:04:12Z"),
      did("s1", read("a.ts")),
      did("s2", ran("npm test", "failed")),
      {
        id: "sa-1",
        at,
        kind: "sub_agent",
        turn_id: "t1",
        sub_agent: "agent-1",
        run: 1,
        status: "completed",
        started_at: at,
      },
      {
        id: "sa-2",
        at,
        kind: "sub_agent",
        turn_id: "t1",
        sub_agent: "agent-2",
        run: 1,
        status: "failed",
        started_at: at,
      },
      did("s3", read("b.ts")),
      said("r1", "Done."),
    ],
    idle,
  );
  const [turn] = turnsOf(parts);
  expect(turn?.label).toBe("Worked for 4m 12s · 1 failed");
  expect(turn?.summaryLabel).toBe("Worked for 4m 12s");
  expect(turn?.summarySpan).toBe("Worked for 4m 12s");
  const subAgentRows = turn?.rows.filter((row) => row.kind === "sub_agent");
  expect(subAgentRows).toHaveLength(2);
  expect(subAgentRows?.every((row) => !row.kept)).toBe(true);
  // Consecutive sub-agents remain their own blocks instead of merging into a step stretch.
  expect(turn?.blocks.map((block) => block.kind)).toEqual([
    "stretch",
    "sub_agent",
    "sub_agent",
    "stretch",
  ]);
});

test("a saved connector result still belongs to its original reply when it finishes later", () => {
  const connectorResult = {
    kind: "run" as const,
    target: "Fixture issue",
    ticketd: [
      {
        verb: "change" as const,
        words: [{ text: "a fixture issue" }],
        connector: "linear",
        receipt: {
          summary: {
            connector: "linear",
            target: "Fixture issue",
            outcome: "made" as const,
            link: null,
            why: null,
          },
          approved_input: null,
          allowed_at: null,
        },
      },
    ],
  };
  const parts = turns(
    [
      {
        id: "a1",
        at,
        kind: "response",
        text: "First reply",
        turn_id: "t1",
        state: "complete",
      },
      {
        id: "u2",
        at,
        kind: "user",
        text: "Another request",
        delivery: "delivered",
      },
      {
        id: "a2",
        at,
        kind: "response",
        text: "Second reply",
        turn_id: "t2",
        state: "complete",
      },
      {
        id: "connector",
        at,
        kind: "steps",
        turn_id: "t1",
        steps: [connectorResult],
      },
    ],
    { activity: "idle", problem: null },
  );

  expect(parts.filter((part) => part.kind === "turn")).toMatchObject([
    {
      turn: {
        final: { text: "First reply" },
        rows: [{ step: connectorResult }],
      },
    },
    { turn: { final: { text: "Second reply" }, rows: [] } },
  ]);
});
