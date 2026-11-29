// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { OpenEvidence } from "./evidence-test-support";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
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

test("copies any evidence value and keeps Edit and Delete in the row menu", async () => {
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
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Actions for Fix" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Edit" }));
  expect(
    await screen.findByRole("dialog", { name: "Edit evidence" }),
  ).toBeTruthy();
  expect(screen.getByLabelText("Name")).toHaveProperty("value", "Fix");
  Reflect.deleteProperty(navigator, "clipboard");
});

test("keeps authored PR evidence usable when GitHub access is lost on refresh", async () => {
  const time = "2026-11-29T10:00:00Z";
  const primary = {
    id: "a",
    kind: "pull_request",
    name: "Saved pull request",
    value: "https://github.com/upstream/repo/pull/5",
    editing_agent: null,
    created_at: time,
    updated_at: time,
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
        current = {
          ...watch,
          observation: null,
          problem: { kind: nextProblem },
        };
      }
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
  expect(screen.getByRole("heading", { name: "Pull requests 1" })).toBeTruthy();
  expect(
    await screen.findByRole("button", {
      name: "Open Verified private title on GitHub",
    }),
  ).toBeTruthy();
  expect(screen.getByText("Draft")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Open Enterprise PR" }),
  ).toBeTruthy();

  const refresh = screen.getByRole("button", { name: "Refresh pull requests" });
  refresh.focus();
  fireEvent.click(refresh);
  expect(
    await screen.findByRole("button", {
      name: "Open Saved pull request on GitHub",
    }),
  ).toBeTruthy();
  expect(screen.queryByText("Verified private title")).toBeNull();
  expect(screen.queryByText("Draft")).toBeNull();
  expect(screen.getByText(/reader.*can’t read this pull request/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "Open on GitHub" })).toBeTruthy();
  expect(document.activeElement).toBe(refresh);

  nextProblem = "project_login_unavailable";
  act(() => window.dispatchEvent(new Event("ticketd:recheck-pull-requests")));
  fireEvent.click(await screen.findByRole("button", { name: "Change login" }));
  expect(openSettings).toHaveBeenCalledWith("source-control", {
    githubHost: "github.com",
    projectId: "project-1",
  });
});
