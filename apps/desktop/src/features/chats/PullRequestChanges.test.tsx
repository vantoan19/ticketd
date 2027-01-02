// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { PullRequestStage } from "./ChatFileStage";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const key = { repository: "acme/widgets", number: 42 };
const tab = {
  kind: "pull-request",
  title: "PR #42",
  request: key,
} as const;
const owner = { kind: "chat", id: "chat-1" } as const;
const commit = "04b385b3a56c1ff6a202fe1cf8f02e147d6b08c9";

afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
});

test("reviews a pull request and a selected commit in the same tab", async () => {
  bridge.invoke.mockImplementation((_command, { commit: selected }) =>
    Promise.resolve({
      commits_incomplete: false,
      changes: {
        commands: [],
        incomplete: Boolean(selected),
        selected: selected ?? "pull_request",
        choices: [
          { id: "pull_request", label: "Whole pull request" },
          { id: commit, label: "04b385b Add an audit note" },
        ],
        files: (selected ? ["audit.md"] : ["audit.md", "src/index.ts"]).map(
          (path) => ({
            path,
            paths: [path],
            from: null,
            incomplete: true,
            diffs: [],
          }),
        ),
      },
    }),
  );
  render(<PullRequestStage owner={owner} tab={tab} />);

  expect(
    await screen.findByRole("heading", { name: "src/index.ts" }),
  ).toBeTruthy();
  fireEvent.keyDown(
    screen.getByRole("button", { name: "Whole pull request" }),
    {
      key: "ArrowDown",
    },
  );
  fireEvent.click(
    await screen.findByRole("menuitemradio", {
      name: "04b385b Add an audit note",
    }),
  );
  expect(
    await screen.findByText("Some changes could not be shown."),
  ).toBeTruthy();
  expect(screen.getByRole("heading", { name: "audit.md" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "src/index.ts" })).toBeNull();
});

test.each([
  ["unauthenticated", /Sign in with the GitHub CLI/],
  ["forbidden", /GitHub login with access to the repository/],
  ["unavailable", /Check your connection to GitHub/],
])("offers recovery from a %s pull request read", async (code, guidance) => {
  bridge.invoke.mockRejectedValue({ code, message: "Fixture read failed" });
  render(<PullRequestStage owner={owner} tab={tab} />);

  expect(await screen.findByText(guidance)).toBeTruthy();
  expect(screen.getByRole("button", { name: "Open on GitHub" })).toBeTruthy();
});
