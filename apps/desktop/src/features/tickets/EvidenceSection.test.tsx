// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { SettingsNavigation } from "@/lib/settings-navigation";
import type { GithubPullRequestWatch } from "@/lib/api/github-pull-requests";
import { formatDateTime } from "@/lib/format";
import { OpenEvidence } from "./evidence-test-support";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";
import { MainObjectTabsContext } from "@/features/tabs/main-object-tabs-context";

const bridge = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
const opener = vi.hoisted(() => ({ openUrl: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/core", () => bridge);
vi.mock("@tauri-apps/api/event", () => ({ listen: bridge.listen }));
vi.mock("@tauri-apps/plugin-opener", () => ({
  ...opener,
  revealItemInDir: vi.fn(),
}));
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  bridge.invoke.mockReset();
  bridge.listen.mockReset();
  opener.openUrl.mockClear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

test("opens linked pull request evidence in the ticket’s Changes tab", async () => {
  const owner = { kind: "ticket", id: "T-KQ5" } as const;
  const registry = createOwnerTabsRegistry();
  const key = { repository: "acme/widgets", number: 42 };
  bridge.invoke.mockImplementation(async (command) => {
    if (command === "ticket_pull_requests") return [];
    return {
      total: 1,
      ordinary_total: 0,
      items: [],
      pull_requests: [
        {
          key,
          evidence: [
            {
              id: "pr-42",
              kind: "pull_request",
              name: "Audit changes",
              value: "https://github.com/acme/widgets/pull/42",
              editing_agent: null,
              created_at: "2026-10-31T10:00:00Z",
              updated_at: "2026-10-31T10:00:00Z",
            },
          ],
        },
      ],
    };
  });
  render(
    <MainObjectTabsContext value={{ registry, extensions: {} }}>
      <OpenEvidence reference={owner.id} />
    </MainObjectTabsContext>,
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: "View changes for Audit changes",
    }),
  );
  expect(registry.forOwner(owner).snapshot().open).toEqual([
    expect.objectContaining({
      kind: "pull-request",
      request: key,
      evidenceId: "pr-42",
      preview: true,
    }),
  ]);
  expect(opener.openUrl).not.toHaveBeenCalled();
  fireEvent.pointerDown(
    screen.getByRole("button", {
      name: "Evidence actions for acme/widgets #42",
    }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Open on GitHub" }),
  );
  expect(opener.openUrl).toHaveBeenCalledWith(
    "https://github.com/acme/widgets/pull/42",
  );
});

test("says an unfolded empty evidence section is empty, with one Add evidence action", async () => {
  bridge.invoke.mockResolvedValue({ items: [], total: 0 });
  render(<OpenEvidence reference="T-KQ5" />);
  expect(await screen.findByText("No evidence yet.")).toBeTruthy();
  expect(screen.getAllByRole("button", { name: "Add evidence" })).toHaveLength(
    1,
  );
  expect(screen.queryByLabelText("Name")).toBeNull();
});

test("copies a value and preserves the Add draft while editing existing evidence", async () => {
  const copy = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: copy },
  });
  bridge.invoke.mockResolvedValue({
    total: 1,
    items: [
      {
        id: "c",
        kind: "commit",
        name: "Fix",
        value: "abc1234",
        editing_agent: null,
        created_at: "2026-10-31T10:00:00Z",
        updated_at: "2026-10-31T10:00:00Z",
      },
    ],
  });
  render(<OpenEvidence reference="T-KQ6" />);
  await screen.findByText("abc1234");
  fireEvent.click(screen.getByRole("button", { name: "Copy Fix" }));
  expect(copy).toHaveBeenCalledWith("abc1234");
  expect(screen.queryByRole("button", { name: "Delete" })).toBeNull();
  const add = within(
    screen.getByRole("region", { name: "Evidence" }),
  ).getByRole("button", { name: "Add evidence" });
  fireEvent.click(add);
  const dialog = screen.getByRole("dialog", { name: "Add evidence" });
  fireEvent.change(within(dialog).getByLabelText("Name"), {
    target: { value: "Draft name" },
  });
  fireEvent.change(within(dialog).getByLabelText("Pull request URL"), {
    target: { value: "https://github.com/upstream/repo/pull/5" },
  });
  fireEvent.keyDown(dialog, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Actions for Fix" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Edit…" }));
  expect(
    await screen.findByRole("dialog", { name: "Edit evidence" }),
  ).toBeTruthy();
  expect(screen.getByLabelText("Name")).toHaveProperty("value", "Fix");
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  fireEvent.click(add);
  expect(screen.getByLabelText("Name")).toHaveProperty("value", "Draft name");
  expect(screen.getByLabelText("Pull request URL")).toHaveProperty(
    "value",
    "https://github.com/upstream/repo/pull/5",
  );

  Reflect.deleteProperty(navigator, "clipboard");
});

test("the populated Evidence section opens the existing editor from its header", async () => {
  bridge.invoke.mockResolvedValue({
    total: 1,
    items: [
      {
        id: "verification",
        kind: "verification",
        name: "Layout comparison",
        value: "Passed",
        editing_agent: null,
        created_at: "2026-10-31T10:00:00Z",
        updated_at: "2026-10-31T10:00:00Z",
      },
    ],
  });
  render(<OpenEvidence reference="T-KQ6" folded />);
  await screen.findByText("Layout comparison");

  const evidence = screen.getByRole("region", { name: "Evidence" });
  const add = within(evidence).getByRole("button", { name: "Add evidence" });
  await userEvent.click(add);
  await screen.findByRole("dialog", { name: "Add evidence" });
  await userEvent.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(add));
});

test("shows the full pull request title on keyboard focus when the text is clipped", async () => {
  const title = "A long pull request title for a narrow ticket pane";
  const time = "2026-11-29T10:00:00Z";
  bridge.invoke.mockImplementation(async (command) => {
    if (command !== "ticket_evidence_page") return [];
    return {
      items: [],
      total: 1,
      ordinary_total: 0,
      pull_requests: [
        {
          key: { repository: "upstream/repo", number: 5 },
          evidence: [
            {
              id: "a",
              kind: "pull_request",
              name: title,
              value: "https://github.com/upstream/repo/pull/5",
              editing_agent: null,
              created_at: time,
              updated_at: time,
            },
          ],
        },
      ],
    };
  });
  render(<OpenEvidence reference="T-KQ8" />);
  const button = await screen.findByRole("button", {
    name: `Open ${title} on GitHub`,
  });
  const text = within(button).getByText(title);
  Object.defineProperties(text, {
    clientWidth: { value: 80 },
    scrollWidth: { value: 240 },
  });
  fireEvent.keyDown(document, { key: "Tab" });
  act(() => button.focus());
  expect((await screen.findByRole("tooltip")).textContent).toBe(title);
});

test("keeps authored PR evidence usable when access is lost during a refresh", async () => {
  const time = "2026-11-29T10:00:00Z";
  const primary = {
    id: "a",
    kind: "pull_request",
    name: "Saved pull request",
    value: "http://github.com:80/upstream/repo/pull/5/files?diff=split#diff-a",
    editing_agent: null,
    created_at: time,
    updated_at: time,
    origin: {
      id: "origin-a",
      created_at: time,
      actor: "codex",
      device_label: null,
      checkout_label: null,
      channel: "command_line",
      source_label: "GitHub",
    },
  };
  const alternate = {
    ...primary,
    id: "b",
    name: "Previously linked PR",
    value: "https://github.com/UPSTREAM/REPO/pull/5",
  };
  const other = {
    ...primary,
    id: "c",
    name: "Enterprise PR",
    value: "https://git.example.com/upstream/repo/pull/5",
    origin: undefined,
  };
  const key = { repository: "upstream/repo", number: 5 };
  const watch = {
    key,
    observation: {
      title: "Verified private title",
      state: "draft",
      ended_at: null,
      last_checked_at: time,
    },
    problem: null,
    login: "reader",
  };
  let nextProblem = "access_denied";
  let current: unknown = watch;
  let observationsChanged: (() => void) | undefined;
  let finishRefresh: (() => void) | undefined;
  let finishObservationRead: (() => void) | undefined;
  let finishRevalidation: (() => void) | undefined;
  let accessRevoked = false;
  let responseSent = false;
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  bridge.listen.mockImplementation((_event: string, listener: () => void) => {
    observationsChanged = listener;
    return Promise.resolve(() => {});
  });
  const openSettings = vi.fn();
  bridge.invoke.mockImplementation((command, args) => {
    if (command === "ticket_evidence_page") {
      return Promise.resolve({
        total: 3,
        ordinary_total: 1,
        items: [other],
        pull_requests: [{ key, evidence: [primary, alternate] }],
      });
    }
    if (command === "ticket_pull_requests") {
      if (args.mode === "refresh") {
        if (nextProblem === "access_denied")
          return new Promise((resolve) => {
            finishRefresh = () => {
              responseSent = true;
              resolve([watch]);
            };
          });
        current = {
          ...watch,
          observation: null,
          problem: { kind: nextProblem },
        };
      }
      if (
        args.mode === "cached" &&
        accessRevoked &&
        nextProblem === "access_denied"
      )
        return new Promise((resolve) => {
          const finish = () => resolve([current]);
          if (responseSent) finishRevalidation = finish;
          else finishObservationRead = finish;
        });
      return Promise.resolve([current]);
    }
    return Promise.resolve(null);
  });

  render(
    <SettingsNavigation value={openSettings}>
      <OpenEvidence reference="T-KQ9" projectId="project-1" />
    </SettingsNavigation>,
  );
  expect(
    await screen.findByRole("heading", { name: "Evidence 3" }),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Refresh pull requests" }),
  ).toBeTruthy();
  expect(
    screen
      .getByRole("list", { name: "Verifications & Git artifacts (1)" })
      .getAttribute("role"),
  ).toBe("list");
  expect(
    await screen.findByRole("button", {
      name: "Open Verified private title on GitHub",
    }),
  ).toBeTruthy();
  expect(screen.getByText("Draft")).toBeTruthy();
  expect(screen.getByText("GitHub · Added by Codex")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Open Enterprise PR" }),
  ).toBeTruthy();

  const refresh = screen.getByRole("button", { name: "Refresh pull requests" });
  refresh.focus();
  fireEvent.click(refresh);
  await waitFor(() => expect(finishRefresh).toBeDefined());
  accessRevoked = true;
  current = { ...watch, observation: null, problem: { kind: nextProblem } };
  act(() => observationsChanged?.());
  await waitFor(() => expect(finishObservationRead).toBeDefined());
  await act(async () => finishRefresh?.());
  expect(screen.queryByText("Verified private title")).toBeNull();
  expect(screen.queryByText("Draft")).toBeNull();
  expect(
    screen.getByRole("button", { name: "Open Saved pull request on GitHub" }),
  ).toBeTruthy();
  await act(async () => finishObservationRead?.());
  expect(
    await screen.findByRole("button", {
      name: "Open Saved pull request on GitHub",
    }),
  ).toBeTruthy();
  expect(screen.queryByText("Verified private title")).toBeNull();
  expect(screen.queryByText("Draft")).toBeNull();
  expect(screen.getByText(/reader.*can’t read this pull request/)).toBeTruthy();
  expect(document.activeElement).toBe(refresh);
  for (const name of ["Open Saved pull request on GitHub", "Open on GitHub"]) {
    fireEvent.click(screen.getByRole("button", { name }));
  }
  expect(opener.openUrl.mock.calls).toEqual([
    ["https://github.com/upstream/repo/pull/5/files?diff=split#diff-a"],
    ["https://github.com/upstream/repo/pull/5/files?diff=split#diff-a"],
  ]);
  await waitFor(() => expect(finishRevalidation).toBeDefined());
  await act(async () => finishRevalidation?.());

  nextProblem = "project_login_unavailable";
  act(() => window.dispatchEvent(new Event("ticketd:recheck-pull-requests")));
  fireEvent.click(await screen.findByRole("button", { name: "Change login" }));
  expect(openSettings).toHaveBeenCalledWith("source-control", {
    githubHost: "github.com",
    projectId: "project-1",
  });
});

test("discloses check details for the current revision while the review stays independent", async () => {
  const time = "2026-11-29T10:00:00Z";
  const originalSha = "a111111111111111111111111111111111111111";
  const nextSha = "b222222222222222222222222222222222222222";
  const url = "https://github.com/upstream/repo/pull/5";
  const key = { repository: "upstream/repo", number: 5 };
  const evidence = {
    id: "a",
    kind: "pull_request",
    name: "Saved pull request",
    value: url,
    editing_agent: null,
    created_at: time,
    updated_at: time,
  };
  const build = {
    id: "run-1",
    name: "Build",
    state: "failed",
    url: `${url}/checks?check_run_id=1`,
  };
  const changes = [
    {
      status: "failed",
      head_sha: originalSha,
      revision: { sha: originalSha, source: "test_merge" },
      items: [
        { ...build, id: "run-2", name: "Tests", state: "running" },
        build,
        { ...build, id: "run-3", name: "Lint", state: "neutral" },
        { ...build, id: "run-6", name: "Deploy", state: "queued" },
      ],
    },
    {
      status: "pending",
      head_sha: nextSha,
      revision: { sha: nextSha, source: "head" },
      items: [{ ...build, id: "run-4", state: "queued" }],
    },
    {
      status: "passed",
      head_sha: nextSha,
      revision: { sha: nextSha, source: "head" },
      items: [
        { ...build, id: "run-4", state: "passed" },
        { ...build, id: "run-5", name: "Scan", state: "skipped" },
      ],
    },
    {
      status: "no_checks",
      head_sha: nextSha,
      revision: { sha: nextSha, source: "head" },
      items: [],
    },
  ];
  let index = 0;
  let observationsChanged: (() => void) | undefined;
  let finishRefresh: (() => void) | undefined;
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  bridge.listen.mockImplementation((_event: string, listener: () => void) => {
    observationsChanged = listener;
    return Promise.resolve(() => {});
  });
  bridge.invoke.mockImplementation((command, args) => {
    if (command === "ticket_evidence_page") {
      return Promise.resolve({
        total: 1,
        ordinary_total: 0,
        items: [],
        pull_requests: [{ key, evidence: [evidence] }],
      });
    }
    if (command === "ticket_pull_requests") {
      if (args.mode === "refresh") index += 1;
      const staged = args.mode === "refresh" && index === 1;
      const watches = [
        {
          key,
          observation: {
            title: "Current pull request",
            state: "open",
            ended_at: null,
            last_checked_at: time,
            review: {
              decision: "changes_requested",
              reviewer: "maintainer",
              submitted_at: time,
              url: `${url}#pullrequestreview-8`,
            },
            checks: changes[staged ? 2 : index],
          },
          problem: null,
          login: "reader",
        },
      ];
      if (staged) {
        return new Promise((resolve) => {
          finishRefresh = () => {
            index = 2;
            resolve(watches);
          };
        });
      }
      return Promise.resolve(watches);
    }
    return Promise.resolve(null);
  });

  const user = userEvent.setup();
  render(<OpenEvidence reference="T-KQ9" />);

  const review = await screen.findByRole("button", {
    name: "Changes requested",
  });
  review.focus();
  await user.keyboard("[Space]");
  expect(await screen.findByText("maintainer")).toBeTruthy();
  await user.keyboard("[Escape]");
  expect(review.getAttribute("aria-expanded")).toBe("false");

  const checks = screen.getByRole("button", { name: "1 check failed" });
  checks.focus();
  await user.keyboard("[Enter]");
  expect(await screen.findByText("Test merge commit")).toBeTruthy();
  expect(screen.getByText(originalSha.slice(0, 7))).toBeTruthy();
  const reported = within(
    screen.getByRole("list", { name: "Reported checks" }),
  );
  expect(
    reported.getAllByRole("listitem").map((item) => item.textContent),
  ).toEqual(["BuildFailed", "TestsRunning", "DeployQueued"]);
  for (const check of reported.getAllByRole("button")) {
    expect(
      check
        .querySelector('[data-icon="inline-start"]')
        ?.getAttribute("aria-hidden"),
    ).toBe("true");
  }
  const firstCheck = reported.getByRole("button", { name: /Build/ });
  firstCheck.focus();
  await user.keyboard("[Escape]");
  expect(document.activeElement).toBe(checks);
  expect(checks.getAttribute("aria-expanded")).toBe("false");
  await user.keyboard("[Enter]");

  const refresh = screen.getByRole("button", { name: "Refresh pull requests" });
  firstCheck.focus();
  fireEvent.click(refresh);
  await waitFor(() => expect(finishRefresh).toBeDefined());
  act(() => observationsChanged?.());
  expect(await screen.findByRole("button", { name: "Checks pending" })).toBe(
    checks,
  );
  expect(document.activeElement).toBe(checks);
  expect(screen.getByRole("button", { name: "Changes requested" })).toBe(
    review,
  );
  expect(screen.queryByText(originalSha.slice(0, 7))).toBeNull();
  expect(screen.getByText(nextSha.slice(0, 7))).toBeTruthy();
  expect(screen.getByText("PR head")).toBeTruthy();
  expect(screen.getByText("Checking…")).toBeTruthy();
  await act(async () => finishRefresh?.());

  expect(await screen.findByRole("button", { name: "Checks passed" })).toBe(
    checks,
  );
  expect(screen.getByText("1 skipped")).toBeTruthy();
  expect(screen.getByText(nextSha.slice(0, 7))).toBeTruthy();

  await user.click(refresh);
  expect(
    await screen.findByRole("button", { name: "No checks reported" }),
  ).toBe(checks);
  expect(screen.queryByRole("list", { name: "Reported checks" })).toBeNull();
});

test.each([
  { first: "cache", timeOrder: "submillisecond timestamps", corrected: false },
  {
    first: "refresh",
    timeOrder: "submillisecond timestamps",
    corrected: false,
  },
  { first: "cache", timeOrder: "a corrected wall clock", corrected: true },
  { first: "refresh", timeOrder: "a corrected wall clock", corrected: true },
] as const)(
  "retains the latest observation for each pull request with $timeOrder when $first finishes first",
  async ({ first, corrected }) => {
    const time = "2026-11-29T10:00:00Z";
    const links = [5, 6].map((number) => ({
      key: { repository: "upstream/repo", number },
      evidence: [
        {
          id: String(number),
          kind: "pull_request",
          name: `Linked pull request ${number}`,
          value: `https://github.com/upstream/repo/pull/${number}`,
          editing_agent: null,
          created_at: time,
          updated_at: time,
        },
      ],
    }));
    function watch(
      number: number,
      title: string,
      checked = time,
      order?: string,
    ): GithubPullRequestWatch {
      return {
        key: { repository: "upstream/repo", number },
        attempt_order: order,
        observation: {
          title,
          state: "open",
          ended_at: null,
          last_checked_at: checked,
        },
        problem: null,
        login: "reader",
      };
    }
    const initial = [watch(5, "Cached five"), watch(6, "Cached six")] as const;
    const afterProgress = [
      watch(
        5,
        "Current five",
        corrected ? "2026-11-29T09:59:00Z" : "2026-11-29T10:01:00.1239Z",
        corrected ? "9007199254740993" : undefined,
      ),
      initial[1],
    ];
    const afterRefresh = [
      watch(
        5,
        "Older five",
        "2026-11-29T10:01:00.1231Z",
        corrected ? "9007199254740992" : undefined,
      ),
      watch(6, "Current six", "2026-11-29T10:01:00Z"),
    ];
    let observationsChanged: (() => void) | undefined;
    let finishRefresh: (() => void) | undefined;
    let finishCache: (() => void) | undefined;
    let progress = false;
    vi.stubGlobal("__TAURI_INTERNALS__", {});
    bridge.listen.mockImplementation((_event: string, listener: () => void) => {
      observationsChanged = listener;
      return Promise.resolve(() => {});
    });
    bridge.invoke.mockImplementation((command, args) => {
      if (command === "ticket_evidence_page")
        return { total: 2, ordinary_total: 0, items: [], pull_requests: links };
      if (command === "ticket_pull_requests") {
        if (args.mode === "refresh")
          return new Promise((resolve) => {
            finishRefresh = () => resolve(afterRefresh);
          });
        if (args.mode === "cached" && progress)
          return new Promise((resolve) => {
            finishCache = () => resolve(afterProgress);
          });
        return initial;
      }
      return null;
    });

    render(<OpenEvidence reference="T-KQ9" />);
    await screen.findByRole("button", { name: "Open Cached five on GitHub" });
    await waitFor(() =>
      expect(
        screen
          .getByRole("button", { name: "Refresh pull requests" })
          .getAttribute("aria-busy"),
      ).not.toBe("true"),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "Refresh pull requests" }),
    );
    await waitFor(() => expect(finishRefresh).toBeDefined());
    progress = true;
    act(() => observationsChanged?.());
    await waitFor(() => expect(finishCache).toBeDefined());
    if (first === "cache") {
      await act(async () => finishCache?.());
      await screen.findByRole("button", {
        name: "Open Current five on GitHub",
      });
      await act(async () => finishRefresh?.());
    } else {
      await act(async () => finishRefresh?.());
      expect(
        screen.queryByRole("button", { name: "Open Current six on GitHub" }),
      ).toBeNull();
      await act(async () => finishCache?.());
    }
    expect(
      screen.getByRole("button", { name: "Open Current five on GitHub" }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Open Current six on GitHub" }),
    ).toBeTruthy();
  },
);

test("a foreground ticket rereads the cache when scheduled observations change", async () => {
  const time = "2026-11-29T10:00:00Z";
  const reference = "T-KQ9";
  const key = { repository: "upstream/repo", number: 5 };
  const link = {
    key,
    evidence: [
      {
        id: "a",
        kind: "pull_request",
        name: "Saved pull request",
        value: "https://github.com/upstream/repo/pull/5",
        editing_agent: null,
        created_at: time,
        updated_at: time,
      },
    ],
  };
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  let observationsChanged: (() => void) | undefined;
  bridge.listen.mockImplementation((name: string, listener: () => void) => {
    expect(name).toBe("pull-request-observations-changed");
    observationsChanged = listener;
    return Promise.resolve(() => {});
  });
  let title = "Cached pull request";
  let revalidationFailed = false;
  let reviewAvailable = true;
  let retryAt: string | null = null;
  bridge.invoke.mockImplementation((command) => {
    if (command === "ticket_evidence_page") {
      return Promise.resolve({
        total: 1,
        ordinary_total: 0,
        items: [],
        pull_requests: [link],
      });
    }
    if (command === "ticket_pull_requests") {
      if (revalidationFailed)
        return Promise.reject(new Error("Unreadable cache"));
      return Promise.resolve([
        {
          key,
          observation: {
            title,
            state: "open",
            ended_at: null,
            last_checked_at: time,
            review: reviewAvailable
              ? {
                  decision: "approved",
                  reviewer: "maintainer",
                  submitted_at: time,
                  url: null,
                }
              : {
                  decision: "required",
                  reviewer: null,
                  submitted_at: null,
                  url: null,
                },
          },
          problem: retryAt ? { kind: "rate_limited", retry_at: retryAt } : null,
          login: "reader",
        },
      ]);
    }
    return Promise.resolve(null);
  });

  render(<OpenEvidence reference={reference} />);
  await screen.findByRole("button", {
    name: "Open Cached pull request on GitHub",
  });
  expect(bridge.invoke).toHaveBeenCalledWith(
    "set_foreground_pull_request_ticket",
    { reference, foreground: true },
  );

  bridge.invoke.mockClear();
  const review = screen.getByRole("button", { name: "Approved" });
  review.focus();
  title = "Scheduled pull request";
  reviewAvailable = false;
  act(() => observationsChanged?.());
  const titleLink = await screen.findByRole("button", {
    name: "Open Scheduled pull request on GitHub",
  });
  expect(document.activeElement).toBe(titleLink);
  expect(screen.getByText("Review required")).toBeTruthy();
  expect(bridge.invoke).toHaveBeenCalledWith("ticket_pull_requests", {
    reference,
    mode: "cached",
  });
  expect(bridge.invoke).not.toHaveBeenCalledWith("ticket_pull_requests", {
    reference,
    mode: "if_stale",
  });

  retryAt = new Date(Date.now() + 120_000).toISOString();
  act(() => observationsChanged?.());
  const retryTime = await screen.findByText(formatDateTime(retryAt, "medium"));
  expect(retryTime.getAttribute("datetime")).toBe(retryAt);
  expect(retryTime.closest('[role="status"]')?.textContent).toContain(
    "Retry at",
  );

  revalidationFailed = true;
  act(() => observationsChanged?.());
  await screen.findByRole("button", {
    name: "Open Saved pull request on GitHub",
  });
  expect(screen.queryByText("Scheduled pull request")).toBeNull();

  act(() => window.dispatchEvent(new Event("blur")));
  expect(bridge.invoke).toHaveBeenCalledWith(
    "set_foreground_pull_request_ticket",
    { reference, foreground: false },
  );
});

test.each([
  { scenario: "transport pause", stillPaused: false, delayRefresh: false },
  { scenario: "persisted pause", stillPaused: true, delayRefresh: false },
  { scenario: "delayed cold refresh", stillPaused: false, delayRefresh: true },
])(
  "rereads the cache at a retry deadline for a $scenario",
  async ({ stillPaused, delayRefresh }) => {
    vi.useFakeTimers();
    const time = "2026-11-29T10:00:00Z";
    vi.setSystemTime(new Date(time));
    const retryAt = "2026-11-29T10:00:01Z";
    const reference = "T-KQ9";
    const key = { repository: "upstream/repo", number: 5 };
    let wasPaused = false;
    let finishRefresh: (() => void) | undefined;
    bridge.invoke.mockImplementation((command, args) => {
      if (command === "ticket_evidence_page") {
        return Promise.resolve({
          total: 1,
          ordinary_total: 0,
          items: [],
          pull_requests: [
            {
              key,
              evidence: [
                {
                  id: "a",
                  kind: "pull_request",
                  name: "Saved pull request",
                  value: "https://github.com/upstream/repo/pull/5",
                  editing_agent: null,
                  created_at: time,
                  updated_at: time,
                },
              ],
            },
          ],
        });
      }
      if (command === "ticket_pull_requests") {
        wasPaused ||= args.mode === "refresh";
        const paused =
          wasPaused && (stillPaused || Date.now() <= Date.parse(retryAt));
        const watches = [
          {
            key,
            observation: delayRefresh
              ? null
              : {
                  title: "Cached pull request",
                  state: "open",
                  ended_at: null,
                  last_checked_at: time,
                },
            problem: paused
              ? { kind: "rate_limited", retry_at: retryAt }
              : null,
            login: "reader",
          },
        ];
        if (delayRefresh && args.mode === "refresh") {
          return new Promise((resolve) => {
            finishRefresh = () => resolve(watches);
          });
        }
        return Promise.resolve(watches);
      }
      return Promise.resolve(null);
    });

    await act(async () => {
      render(<OpenEvidence reference={reference} />);
    });
    if (delayRefresh) wasPaused = true;
    await act(async () => {
      fireEvent.click(
        screen.getByRole("button", { name: "Refresh pull requests" }),
      );
    });
    expect(screen.getByText("GitHub has paused requests.")).toBeTruthy();

    bridge.invoke.mockClear();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(bridge.invoke).not.toHaveBeenCalledWith(
      "ticket_pull_requests",
      expect.anything(),
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(Boolean(screen.queryByText("GitHub has paused requests."))).toBe(
      stillPaused,
    );
    const title = delayRefresh ? "Saved pull request" : "Cached pull request";
    expect(
      screen.getByRole("button", { name: `Open ${title} on GitHub` }),
    ).toBeTruthy();
    if (delayRefresh) {
      expect(finishRefresh).toBeDefined();
      await act(async () => finishRefresh?.());
      expect(screen.queryByText("GitHub has paused requests.")).toBeNull();
    }

    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    const cachedRead = ["ticket_pull_requests", { reference, mode: "cached" }];
    expect(
      bridge.invoke.mock.calls.filter(
        ([command]) => command === "ticket_pull_requests",
      ),
    ).toEqual(delayRefresh ? [cachedRead, cachedRead] : [cachedRead]);
  },
);

test("an open pull request becomes historical when its cached observation expires", async () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-11-29T10:00:00Z"));
  const time = "2026-11-29T10:00:00Z";
  const key = { repository: "upstream/repo", number: 5 };
  bridge.invoke.mockImplementation((command) => {
    if (command === "ticket_evidence_page") {
      return Promise.resolve({
        total: 1,
        ordinary_total: 0,
        items: [],
        pull_requests: [
          {
            key,
            evidence: [
              {
                id: "a",
                kind: "pull_request",
                name: "Saved pull request",
                value: "https://github.com/upstream/repo/pull/5",
                editing_agent: null,
                created_at: time,
                updated_at: time,
              },
            ],
          },
        ],
      });
    }
    if (command === "ticket_pull_requests") {
      return Promise.resolve([
        {
          key,
          observation: {
            title: "Cached pull request",
            state: "open",
            ended_at: null,
            last_checked_at: time,
          },
          fresh_until: "2026-11-29T10:05:00Z",
          problem: null,
          login: "reader",
        },
      ]);
    }
    return Promise.resolve(null);
  });

  await act(async () => {
    render(<OpenEvidence reference="T-KQ9" />);
  });
  expect(
    screen.getByRole("button", { name: "Open Cached pull request on GitHub" }),
  ).toBeTruthy();
  expect(screen.queryByText("Stale")).toBeNull();
  act(() => vi.advanceTimersByTime(299_999));
  expect(screen.queryByText("Stale")).toBeNull();
  act(() => vi.advanceTimersByTime(1));
  expect(screen.getByText("Stale")).toBeTruthy();
  expect(screen.getByText("Last checked")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Open Cached pull request on GitHub" }),
  ).toBeTruthy();
});

test.each([
  { lastState: "merged", label: "merged", focusFold: true },
  { lastState: "closed", label: "merged or closed", focusFold: false },
] as const)(
  "folds $label PRs as observations arrive and keeps focus reachable",
  async ({ lastState, label, focusFold }) => {
    const time = "2026-11-29T10:00:00Z";
    const makeLink = (number: number) => ({
      key: { repository: "upstream/repo", number },
      evidence: [
        {
          id: `pr-${number}`,
          kind: "pull_request",
          name: `PR ${number}`,
          value: `https://github.com/upstream/repo/pull/${number}`,
          editing_agent: null,
          created_at: time,
          updated_at: time,
        },
      ],
    });
    const makeWatch = (
      number: number,
      state: "open" | "merged" | "closed",
      title: string,
    ) => ({
      key: { repository: "upstream/repo", number },
      observation: {
        title,
        state,
        ended_at: state === "open" ? null : time,
        last_checked_at: time,
        review: {
          decision: "approved",
          reviewer: "alice",
          submitted_at: time,
          url: null,
        },
        checks: {
          status: "passed",
          head_sha: "abc1234",
          revision: null,
          items: [],
        },
      },
      problem: null,
      login: "reader",
    });
    let finishCheck: (items: ReturnType<typeof makeWatch>[]) => void = () => {};
    const observations = new Promise<ReturnType<typeof makeWatch>[]>(
      (resolve) => {
        finishCheck = resolve;
      },
    );
    bridge.invoke.mockImplementation(async (command, args) => {
      if (command === "ticket_evidence_page") {
        return {
          total: 3,
          ordinary_total: 0,
          items: [],
          pull_requests: [makeLink(101), makeLink(102), makeLink(103)],
        };
      }
      if (command === "ticket_pull_requests") {
        return args.mode === "cached" ? [] : observations;
      }
      return null;
    });

    const { container } = render(
      <>
        <button type="button">Outside Evidence</button>
        <OpenEvidence reference="T-KQ9" />
      </>,
    );
    const authored = await screen.findByRole("button", {
      name: "Open PR 102 on GitHub",
    });
    act(() => authored.focus());
    const outside = screen.getByRole("button", { name: "Outside Evidence" });
    if (!focusFold) act(() => outside.focus());
    await act(async () => {
      finishCheck([
        makeWatch(101, "open", "Primary active fix"),
        makeWatch(102, "merged", "Earlier prep PR"),
        makeWatch(103, lastState, "First cleanup PR"),
      ]);
    });
    expect(
      await screen.findByRole("button", {
        name: "Open Primary active fix on GitHub",
      }),
    ).toBeTruthy();
    expect(container.querySelector(".evidence-proof-tray")).not.toBeNull();
    expect(screen.queryByText("Earlier prep PR")).toBeNull();
    expect(screen.queryByText("First cleanup PR")).toBeNull();

    const fold = screen.getByRole("button", {
      name: `+2 ${label} PRs (#102, #103)`,
    });
    expect(document.activeElement).toBe(focusFold ? fold : outside);
    expect(fold.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(fold);
    expect(fold.getAttribute("aria-expanded")).toBe("true");
    expect(
      screen.getByRole("button", { name: "Open Earlier prep PR on GitHub" }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Open First cleanup PR on GitHub" }),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: `Hide ${label} PRs` }));
    expect(screen.queryByText("Earlier prep PR")).toBeNull();
  },
);

test("caps expanded PR failing CI checks at 3 behind +N more failed", async () => {
  const time = "2026-11-29T10:00:00Z";
  const url = "https://github.com/upstream/repo/pull/9";
  const key = { repository: "upstream/repo", number: 9 };
  bridge.invoke.mockImplementation((command) => {
    if (command === "ticket_evidence_page") {
      return Promise.resolve({
        total: 1,
        ordinary_total: 0,
        items: [],
        pull_requests: [
          {
            key,
            evidence: [
              {
                id: "pr-9",
                kind: "pull_request",
                name: "PR 9",
                value: url,
                editing_agent: null,
                created_at: time,
                updated_at: time,
              },
            ],
          },
        ],
      });
    }
    if (command === "ticket_pull_requests") {
      return Promise.resolve([
        {
          key,
          observation: {
            title: "Heavy failing PR",
            state: "open",
            ended_at: null,
            last_checked_at: time,
            checks: {
              status: "failed",
              head_sha: "abc1234",
              revision: { sha: "abc1234", source: "head" },
              items: [1, 2, 3, 4, 5].map((n) => ({
                id: `chk-${n}`,
                name: `Check ${n}`,
                state: "failed",
                url: `${url}/checks?check_run_id=${n}`,
              })),
            },
          },
          problem: null,
          login: "reader",
        },
      ]);
    }
    return Promise.resolve(null);
  });

  render(<OpenEvidence reference="T-KQ9" />);
  const toggleChecks = await screen.findByRole("button", {
    name: "5 checks failed",
  });
  fireEvent.click(toggleChecks);
  const reported = within(
    await screen.findByRole("list", { name: "Reported checks" }),
  );
  expect(reported.getAllByRole("listitem")).toHaveLength(3);
  expect(reported.getByText("Check 1")).toBeTruthy();
  expect(reported.getByText("Check 3")).toBeTruthy();
  expect(reported.queryByText("Check 4")).toBeNull();

  const moreFailed = screen.getByRole("button", { name: "+2 more failed" });
  expect(moreFailed.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(moreFailed);
  expect(moreFailed.getAttribute("aria-expanded")).toBe("true");
  expect(reported.getAllByRole("listitem")).toHaveLength(5);
  expect(reported.getByText("Check 4")).toBeTruthy();
  expect(reported.getByText("Check 5")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Show fewer" }));
  expect(reported.getAllByRole("listitem")).toHaveLength(3);
  expect(reported.queryByText("Check 4")).toBeNull();
});
