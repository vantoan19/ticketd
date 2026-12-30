import { expect, test } from "vitest";
import {
  extractTurnGitCommits,
  formatDiffStat,
  formatGitInspectMeta,
  summarizePendingDiff,
} from "@/features/chats/chat-git";
import type { Turn } from "@/features/chats/model";

function baseTurn(over: Partial<Turn> = {}): Turn {
  return {
    key: "turn-1",
    live: false,
    unconfirmed: false,
    label: "Worked for 11s · 2 steps",
    rows: [],
    changes: [],
    blocks: [],
    ids: ["turn-1"],
    ...over,
  };
}

test("extractTurnGitCommits extracts commit SHA, branch, title/body, diffstat, check status, and diff target", () => {
  const turn = baseTurn({
    rows: [
      {
        kind: "step",
        key: "s1:0",
        step: {
          kind: "run",
          target: "git add -A && git commit",
          command:
            'git add -A && git commit -m "feat(core): refuse live workspace in debug builds" -m "Wire guard_dev_workspace() ahead of migrations."',
          state: "done",
          exit_code: 0,
          output: [
            "[chat-7277 a4f2c91d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b] feat(core): refuse live workspace in debug builds",
            " 3 files changed, 84 insertions(+), 19 deletions(-)",
          ].join("\n"),
        },
      },
      {
        kind: "step",
        key: "s1:1",
        step: {
          kind: "run",
          target: "./scripts/check fast",
          command: "./scripts/check fast",
          state: "done",
          exit_code: 0,
          result: "4/4 passed",
        },
      },
    ],
    files: {
      id: "files-1",
      at: "2026-12-08T15:06:00Z",
      kind: "files",
      turn_id: "turn-1",
      state: "ended",
      files: [
        {
          path: "src/storage.rs",
          open_path: "src/storage.rs",
          kind: "modified",
          confirmed: true,
          added_lines: 42,
          removed_lines: 8,
        },
      ],
    },
  });

  expect(extractTurnGitCommits(turn)).toEqual([
    {
      key: "s1:0:a4f2c91d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b",
      sha: "a4f2c91d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b",
      shortSha: "a4f2c91",
      branch: "chat-7277",
      detached: false,
      title: "feat(core): refuse live workspace in debug builds",
      body: "Wire guard_dev_workspace() ahead of migrations.",
      filesChanged: 3,
      added: 84,
      removed: 19,
      check: {
        status: "passed",
        label: "check fast · 4/4 passed",
      },
      diffTarget: {
        path: "src/storage.rs",
        title: "src/storage.rs",
        toolId: "files-1",
      },
    },
  ]);
});

test("extractTurnGitCommits handles root-commit, detached HEAD, multiline -m body, and edit-step diff fallback", () => {
  const turn = baseTurn({
    rows: [
      {
        kind: "step",
        key: "s0:0",
        step: {
          kind: "edit",
          target: "src/main.rs",
          targets: [{ text: "src/main.rs" }],
          state: "done",
          toolId: "tool-edit",
        },
      },
      {
        kind: "step",
        key: "s1:0",
        step: {
          kind: "run",
          target: "git commit",
          command:
            'git commit -m "fix: guard startup\n\nKeep dev database isolated."',
          state: "done",
          exit_code: 0,
          output: [
            "[detached HEAD 9e1d2c3] fix: guard startup",
            " 1 file changed, 5 deletions(-)",
          ].join("\n"),
        },
      },
      {
        kind: "step",
        key: "s1:1",
        step: {
          kind: "run",
          target: "cargo test",
          command: "cargo test -p ticketd-core",
          state: "failed",
          exit_code: 101,
        },
      },
    ],
  });

  expect(extractTurnGitCommits(turn)).toEqual([
    {
      key: "s1:0:9e1d2c3",
      sha: "9e1d2c3",
      shortSha: "9e1d2c3",
      branch: null,
      detached: true,
      title: "fix: guard startup",
      body: "Keep dev database isolated.",
      filesChanged: 1,
      added: 0,
      removed: 5,
      check: {
        status: "failed",
        label: "cargo test · failed",
      },
      diffTarget: {
        path: "src/main.rs",
        title: "src/main.rs",
        toolId: "tool-edit",
      },
    },
  ]);
});

test("extractTurnGitCommits ignores failed commits, dry-runs, and unrelated git commands", () => {
  const turn = baseTurn({
    rows: [
      {
        kind: "step",
        key: "s:0",
        step: {
          kind: "run",
          target: "git status",
          command: "git log --grep=commit && git status",
          state: "done",
          output: "[main abc1234] fake log line",
        },
      },
      {
        kind: "step",
        key: "s:1",
        step: {
          kind: "run",
          target: "git commit --dry-run",
          command: 'git commit --dry-run -m "preview"',
          state: "done",
          output: "[main abc1234] preview",
        },
      },
      {
        kind: "step",
        key: "s:2",
        step: {
          kind: "run",
          target: "git commit",
          command: 'git commit -m "blocked"',
          state: "failed",
          exit_code: 1,
          output: "[main abc1234] blocked",
        },
      },
      {
        kind: "step",
        key: "s:3",
        step: {
          kind: "run",
          target: "echo",
          command: 'echo "git commit"',
          state: "done",
          output: "[main abc1234] echoed",
        },
      },
    ],
  });

  expect(extractTurnGitCommits(turn)).toEqual([]);
});

test("a later benchmark or unrelated command cannot overwrite the reported failed check", () => {
  const turn = baseTurn({
    rows: [
      {
        kind: "step",
        key: "commit",
        step: {
          kind: "run",
          target: 'git commit -m "Finish migration"',
          output: "[main 012abcd] Finish migration",
          state: "done",
        },
      },
      {
        kind: "step",
        key: "check",
        step: {
          kind: "run",
          target: "npm run test:all",
          state: "failed",
          exit_code: 1,
        },
      },
      {
        kind: "step",
        key: "bench",
        step: {
          kind: "run",
          target: "npm run benchmark",
          state: "done",
          exit_code: 0,
        },
      },
    ],
  });

  expect(extractTurnGitCommits(turn)[0]?.check).toEqual({
    status: "failed",
    label: "npm run test:all · failed",
  });
});

test.each([
  ["another Step working folder", "npm test", "/work/unrelated"],
  [
    "an explicit directory change",
    "cd /work/unrelated && npm test",
    "/work/chat",
  ],
  [
    "a package-manager directory override",
    "npm test --prefix /work/unrelated",
    "/work/chat",
  ],
  ["the CI job planner", "./scripts/check plan HEAD", "/work/chat"],
  ["a TypeScript config query", "tsc --showConfig", "/work/chat"],
  ["TypeScript setup", "tsc --init", "/work/chat"],
  ["TypeScript build cleanup", "tsc -b --clean", "/work/chat"],
  ["TypeScript compiler dry-run", "tsc -b -d --dry", "/work/chat"],
  ["TypeScript version", "tsc --version", "/work/chat"],
  ["a Cargo test compile without running", "cargo test --no-run", "/work/chat"],
  ["a Nextest test listing", "cargo nextest list", "/work/chat"],
  ["an ESLint environment query", "eslint --env-info", "/work/chat"],
  ["a pytest fixture listing", "pytest --fixtures", "/work/chat"],
  ["test discovery", "vitest list", "/work/chat"],
])(
  "a success from %s leaves the commit without a reported check",
  (_context, command, folder) => {
    const turn = baseTurn({
      rows: [
        {
          kind: "step",
          key: "commit",
          step: {
            kind: "run",
            target: 'git commit -m "Finish migration"',
            output: "[main 012abcd] Finish migration",
            folder: "/work/chat",
            state: "done",
          },
        },
        {
          kind: "step",
          key: "later",
          step: {
            kind: "run",
            target: command,
            folder,
            state: "done",
            exit_code: 0,
          },
        },
      ],
    });

    expect(extractTurnGitCommits(turn)[0]?.check).toBeNull();
  },
);

test.each([
  ["git switch unrelated", "/work/chat", null],
  ["git checkout --detach 89abcde", "/work/chat", null],
  ["git -C /work/chat reset --hard HEAD~1", "/work/unrelated", null],
  ["echo switching && git switch unrelated", "/work/chat", null],
  ["git pull --ff-only", "/work/chat", null],
  ["git rebase main", "/work/chat", null],
  ["git cherry-pick 89abcde", "/work/chat", null],
  ["git switch unrelated", "/work/unrelated", null],
  ["git status", "/work/unrelated", "npm test · passed"],
  ["git status", "/work/chat", "npm test · passed"],
  ["git status --short", "/work/chat", "npm test · passed"],
  ["git diff --stat", "/work/chat", "npm test · passed"],
  ["git bisect start HEAD HEAD~5", "/work/chat", null],
  ["git checkout alternate -- .", "/work/chat", null],
  ["git checkout -- fixture.txt", "/work/chat", null],
  ["git restore --source alternate -- .", "/work/chat", null],
  ["git stash pop", "/work/chat", null],
  ["git apply patch.diff", "/work/chat", null],
  ["git custom-alias", "/work/chat", null],
  ["cp alternate.ts src/limiter.ts", "/work/chat", null],
  ["git status > src/limiter.ts", "/work/chat", null],
  ["git status && git apply patch.diff", "/work/chat", null],
  ["eslint --fix src", "/work/chat", null],
])(
  "attributes later checks only while their checkout is known (%s in %s)",
  (command, folder, expected) => {
    const turn = baseTurn({
      rows: [
        {
          kind: "step",
          key: "commit",
          step: {
            kind: "run",
            target: 'git commit -m "Finish migration"',
            output: "[main 012abcd] Finish migration",
            folder: "/work/chat",
            state: "done",
          },
        },
        {
          kind: "step",
          key: "git-command",
          step: { kind: "run", target: command, folder, state: "done" },
        },
        {
          kind: "step",
          key: "check",
          step: {
            kind: "run",
            target: "npm test",
            folder: "/work/chat",
            state: "done",
            exit_code: 0,
          },
        },
      ],
    });

    expect(extractTurnGitCommits(turn)[0]?.check?.label ?? null).toBe(expected);
  },
);

test.each(["edit", "create", "delete"] as const)(
  "a later test cannot credit an earlier commit after a %s Step",
  (kind) => {
    const turn = baseTurn({
      rows: [
        {
          kind: "step",
          key: "commit",
          step: {
            kind: "run",
            target: 'git commit -m "Finish migration"',
            output: "[main 012abcd] Finish migration",
            state: "done",
          },
        },
        {
          kind: "step",
          key: "mutation",
          step: { kind, target: "src/limiter.ts", state: "done" },
        },
        {
          kind: "step",
          key: "check",
          step: {
            kind: "run",
            target: "npm test",
            state: "done",
            exit_code: 0,
          },
        },
      ],
    });

    expect(extractTurnGitCommits(turn)[0]?.check).toBeNull();
  },
);

test("a passing lint check cannot clear a failed test for the same commit", () => {
  const turn = baseTurn({
    rows: [
      {
        kind: "step",
        key: "commit",
        step: {
          kind: "run",
          target: 'git commit -m "Finish migration"',
          output: "[main 012abcd] Finish migration",
          state: "done",
        },
      },
      {
        kind: "step",
        key: "test",
        step: {
          kind: "run",
          target: "npm test",
          state: "failed",
          exit_code: 1,
        },
      },
      {
        kind: "step",
        key: "lint",
        step: {
          kind: "run",
          target: "npm run lint",
          state: "done",
          exit_code: 0,
        },
      },
    ],
  });

  expect(extractTurnGitCommits(turn)[0]?.check).toEqual({
    status: "failed",
    label: "npm test · failed",
  });
});

test("formatDiffStat uses typographic minus U+2212 and formatGitInspectMeta formats telemetry cleanly", () => {
  expect(formatDiffStat(84, 19)).toBe("+84 \u221219");
  expect(formatDiffStat(84, 19)).not.toContain("-");

  expect(
    formatGitInspectMeta(
      {
        is_git_repo: true,
        branch: "chat-7277",
        detached: false,
        ahead: 2,
        behind: 0,
        dirty_count: 3,
        staged_count: 1,
        dirty_added: 0,
        dirty_removed: 0,
        pr_url: null,
      },
      null,
    ),
  ).toBe("↑2 · 3 changed");

  expect(
    formatGitInspectMeta(
      {
        is_git_repo: true,
        branch: "chat-7277",
        detached: false,
        ahead: 0,
        behind: 1,
        dirty_count: 1,
        staged_count: 0,
        dirty_added: 0,
        dirty_removed: 0,
        pr_url: null,
      },
      null,
    ),
  ).toBe("↓1 · 1 changed");

  expect(
    formatGitInspectMeta(
      {
        is_git_repo: true,
        branch: "chat-7277",
        detached: false,
        ahead: 3,
        behind: 0,
        dirty_count: 0,
        staged_count: 0,
        dirty_added: 0,
        dirty_removed: 0,
        pr_url: null,
      },
      "a4f2c91",
    ),
  ).toBe("↑3 · clean");

  expect(
    formatGitInspectMeta(
      {
        is_git_repo: true,
        branch: "main",
        detached: false,
        ahead: 0,
        behind: 0,
        dirty_count: 0,
        staged_count: 0,
        dirty_added: 0,
        dirty_removed: 0,
        pr_url: null,
      },
      null,
    ),
  ).toBe("clean");
});

test("summarizePendingDiff uses live tracked dirty_added/dirty_removed when present and null otherwise", () => {
  expect(
    summarizePendingDiff({
      is_git_repo: true,
      branch: "chat-7277",
      detached: false,
      ahead: 1,
      behind: 0,
      dirty_count: 3,
      staged_count: 1,
      dirty_added: 14,
      dirty_removed: 3,
      pr_url: null,
    }),
  ).toEqual({ fileCount: 3, added: 14, removed: 3 });

  expect(
    summarizePendingDiff({
      is_git_repo: true,
      branch: "chat-7277",
      detached: false,
      ahead: 0,
      behind: 0,
      dirty_count: 2,
      staged_count: 0,
      dirty_added: 0,
      dirty_removed: 0,
      pr_url: null,
    }),
  ).toEqual({ fileCount: 2, added: null, removed: null });
});
