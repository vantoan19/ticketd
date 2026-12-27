// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { OpenEvidence } from "./evidence-test-support";

afterEach(cleanup);

vi.mock("@tauri-apps/api/core", () => {
  let items: unknown[] = [];
  return {
    invoke: vi.fn(
      async (command: string, args: { input?: object; id?: string }) => {
        if (command === "ticket_evidence_page")
          return { items, total: items.length };
        if (command === "add_evidence") {
          const item = {
            ...args.input,
            id: "1",
            created_at: "now",
            updated_at: "now",
          };
          items = [item];
          return item;
        }
        if (command === "delete_evidence") {
          items = [];
          return;
        }
      },
    ),
  };
});
test("adds and removes a verification result", async () => {
  const view = render(<OpenEvidence reference="T-KQ1" />);
  Element.prototype.scrollIntoView = vi.fn();
  expect(screen.queryByRole("combobox", { name: "Type" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  fireEvent.keyDown(screen.getByRole("combobox", { name: "Type" }), {
    key: "Enter",
  });
  fireEvent.click(await screen.findByRole("option", { name: /^Verification/ }));
  fireEvent.change(screen.getByLabelText("Name"), {
    target: { value: "Tests" },
  });
  fireEvent.change(screen.getByLabelText("What was checked and its outcome"), {
    target: { value: "Unit tests passed" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  expect(await screen.findByText("Unit tests passed")).toBeTruthy();
  fireEvent.pointerDown(
    await screen.findByRole("button", { name: "Actions for Tests" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Delete" }));
  await waitFor(() =>
    expect(screen.queryByText("Unit tests passed")).toBeNull(),
  );
  view.unmount();
});

test("right-clicking evidence offers Edit, Copy and Delete, and Delete keeps its Undo", async () => {
  const view = render(<OpenEvidence reference="T-KQ1" />);
  Element.prototype.scrollIntoView = vi.fn();
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  fireEvent.keyDown(screen.getByRole("combobox", { name: "Type" }), {
    key: "Enter",
  });
  fireEvent.click(await screen.findByRole("option", { name: /^Verification/ }));
  fireEvent.change(screen.getByLabelText("Name"), {
    target: { value: "Tests" },
  });
  fireEvent.change(screen.getByLabelText("What was checked and its outcome"), {
    target: { value: "Unit tests passed" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  await screen.findByText("Unit tests passed");
  // The save settles after the row appears; a pending row has no menu.
  await waitFor(() =>
    expect(
      (
        screen.getByRole("button", {
          name: "Actions for Tests",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false),
  );
  fireEvent.contextMenu(screen.getByText("Tests", { selector: "strong" }));
  const menu = await screen.findByRole("menu", { name: "Tests actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Edit…", "Copy", "Delete"]);
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Delete" }));
  await waitFor(() =>
    expect(screen.queryByText("Unit tests passed")).toBeNull(),
  );
  view.unmount();
});

test("retries a lost response with the same request ID and uses a new ID for a different submission", async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  const mock = vi.mocked(invoke);
  mock.mockClear();
  let first = true;
  mock.mockImplementation(async (command, args) => {
    if (command === "ticket_evidence_page") return { items: [], total: 0 };
    if (command === "add_evidence") {
      if (first) {
        first = false;
        throw { code: "workspace_locked", message: "response lost" };
      }
      return {
        ...(args as { input: object }).input,
        id: "new",
        created_at: "now",
        updated_at: "now",
      };
    }
  });
  const view = render(<OpenEvidence reference="T-KQ2" />);
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  fireEvent.change(screen.getByLabelText("Name"), { target: { value: "PR" } });
  fireEvent.change(screen.getByLabelText("Pull request URL"), {
    target: { value: "https://example.com/pr" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  await screen.findByRole("alert");
  expect(screen.getByLabelText("Name")).toHaveProperty("value", "PR");
  expect(screen.getByLabelText("Pull request URL")).toHaveProperty(
    "value",
    "https://example.com/pr",
  );
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(
      mock.mock.calls.filter(([name]) => name === "add_evidence"),
    ).toHaveLength(2),
  );
  const calls = mock.mock.calls.filter(([name]) => name === "add_evidence");
  expect(calls[1]?.[1]).toEqual(calls[0]?.[1]);
  expect(calls[1]?.[1]).toMatchObject({ reference: "T-KQ2" });
  expect((calls[0]?.[1] as { requestId: string }).requestId).toBe(
    (calls[1]?.[1] as { requestId: string }).requestId,
  );
  await waitFor(() => expect(screen.queryByLabelText("Name")).toBeNull());
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  fireEvent.change(screen.getByLabelText("Name"), {
    target: { value: "Other" },
  });
  fireEvent.change(screen.getByLabelText("Pull request URL"), {
    target: { value: "https://example.com/other" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  await waitFor(() =>
    expect(
      mock.mock.calls.filter(([name]) => name === "add_evidence"),
    ).toHaveLength(3),
  );
  expect(
    (
      mock.mock.calls.filter(([name]) => name === "add_evidence")[2]?.[1] as {
        requestId: string;
      }
    ).requestId,
  ).not.toBe((calls[0]?.[1] as { requestId: string }).requestId);
  view.unmount();
});

test("disables evidence controls while a write is pending", async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  const mock = vi.mocked(invoke);
  mock.mockReset();
  let complete: (value: unknown) => void = () => {};
  mock.mockImplementation(async (command) => {
    if (command === "ticket_evidence_page") return { items: [], total: 0 };
    if (command === "add_evidence")
      return new Promise((resolve) => {
        complete = resolve;
      });
  });
  const view = render(<OpenEvidence reference="T-KQ3" />);
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  fireEvent.change(screen.getByLabelText("Name"), { target: { value: "PR" } });
  fireEvent.change(screen.getByLabelText("Pull request URL"), {
    target: { value: "https://example.com/pr" },
  });
  const button = screen.getByRole("button", { name: "Add evidence" });
  fireEvent.click(button);
  expect(button.matches(":disabled")).toBe(true);
  fireEvent.click(button);
  expect(
    mock.mock.calls.filter(([name]) => name === "add_evidence"),
  ).toHaveLength(1);
  complete({
    id: "one",
    name: "PR",
    value: "https://example.com/pr",
    kind: "pull_request",
    editing_agent: null,
    created_at: "now",
    updated_at: "now",
  });
  await waitFor(() => expect(screen.queryByLabelText("Name")).toBeNull());
  view.unmount();
});

test("copies any evidence value on explicit request", async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  const copy = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: copy },
  });
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "ticket_evidence_page")
      return {
        total: 1,
        items: [
          {
            id: "pr",
            kind: "pull_request",
            name: "Review",
            value: "https://example.com/pr/1",
            editing_agent: null,
            created_at: "now",
            updated_at: "now",
          },
        ],
      };
  });
  const view = render(<OpenEvidence reference="T-KQ4" />);
  fireEvent.click(await screen.findByRole("button", { name: "Copy Review" }));
  expect(copy).toHaveBeenCalledWith("https://example.com/pr/1");
  await screen.findByText("Copied");
  view.unmount();
  Reflect.deleteProperty(navigator, "clipboard");
});

test("a full commit hash is shown short, with the whole value on hover", async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  const full = "0123456789abcdef0123456789abcdef01234567";
  vi.mocked(invoke).mockImplementation(async (command: string) =>
    command === "ticket_evidence_page"
      ? {
          total: 1,
          items: [
            {
              id: "c1",
              kind: "commit",
              name: "Fix",
              value: full,
              created_at: "2026-01-01T00:00:00Z",
              updated_at: "2026-01-01T00:00:00Z",
              editing_agent: null,
            },
          ],
        }
      : undefined,
  );
  render(<OpenEvidence reference="T-KQ2" />);
  const value = await screen.findByText("0123456789");
  fireEvent.pointerMove(value);
  expect((await screen.findByRole("tooltip")).textContent).toBe(full);
});

test("Add evidence stays disabled with its reason until name and evidence are filled", async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "ticket_evidence_page") return { items: [], total: 0 };
    if (command === "classify_github_pull_request") {
      return { repository: "example/app", number: 42 };
    }
  });
  render(<OpenEvidence reference="T-KQ1" />);
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("combobox", { name: "Type" }),
    ),
  );
  const primary = screen.getByRole("button", { name: "Add evidence" });
  expect(primary).toHaveProperty("disabled", true);
  expect(screen.getByText("Add a name to continue.")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Name"), { target: { value: "PR" } });
  expect(screen.getByText("Add the evidence to continue.")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Pull request URL"), {
    target: { value: "https://github.com/example/app/pull/42" },
  });
  expect(
    await screen.findByText(
      "After saving, Ticketd checks this pull request with your GitHub CLI login.",
    ),
  ).toBeTruthy();
  expect(primary).toHaveProperty("disabled", false);
});

test("the Evidence composer uses the core classification for GitHub PR links", async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  const invalid = "http://github.com/example/app/pull/0";
  const linked = "https://github.com/example/app/pull/42/files?diff=split";
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "ticket_evidence_page") return { items: [], total: 0 };
    if (command === "classify_github_pull_request") {
      return (args as { value: string }).value === linked
        ? { repository: "example/app", number: 42 }
        : null;
    }
  });
  const advice =
    "After saving, Ticketd checks this pull request with your GitHub CLI login.";
  render(<OpenEvidence reference="T-KQ1" />);
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  fireEvent.change(screen.getByLabelText("Pull request URL"), {
    target: { value: invalid },
  });
  expect(screen.getByLabelText("Name")).toHaveProperty("value", "");
  expect(screen.queryByText(advice)).toBeNull();
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("classify_github_pull_request", {
      value: invalid,
    }),
  );
  fireEvent.change(screen.getByLabelText("Pull request URL"), {
    target: { value: linked },
  });
  expect(await screen.findByText(advice)).toBeTruthy();
  expect(screen.getByLabelText("Name")).toHaveProperty("value", "PR #42");
});

test("a delayed GitHub link suggestion cannot replace a newer Evidence draft", async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  let finish: (() => void) | undefined;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "ticket_evidence_page") return { items: [], total: 0 };
    if (command === "classify_github_pull_request") {
      return new Promise((resolve) => {
        finish = () => resolve({ repository: "example/app", number: 42 });
      });
    }
  });
  render(<OpenEvidence reference="T-KQ1" />);
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  const value = screen.getByLabelText("Pull request URL");
  const github = "https://github.com/example/app/pull/42";
  fireEvent.change(value, { target: { value: github } });
  await waitFor(() => expect(finish).toBeTypeOf("function"));
  fireEvent.change(screen.getByLabelText("Name"), {
    target: { value: "Original link" },
  });
  const other = "https://example.com/pr/1";
  fireEvent.change(value, { target: { value: other } });
  await act(async () => finish?.());
  expect(value).toHaveProperty("value", other);
  expect(screen.getByLabelText("Name")).toHaveProperty(
    "value",
    "Original link",
  );
  expect(screen.queryByText(/After saving, Ticketd checks/)).toBeNull();
});

test("Cancel discards the draft but Escape keeps it", async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  const mock = vi.mocked(invoke);
  mock.mockClear();
  render(<OpenEvidence reference="T-KQ1" />);
  const add = screen.getByRole("button", { name: "Add evidence" });
  fireEvent.click(add);
  fireEvent.change(screen.getByLabelText("Name"), {
    target: { value: "Draft name" },
  });
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await waitFor(() => expect(document.activeElement).toBe(add));
  fireEvent.click(add);
  expect((screen.getByLabelText("Name") as HTMLInputElement).value).toBe(
    "Draft name",
  );
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  fireEvent.click(add);
  expect((screen.getByLabelText("Name") as HTMLInputElement).value).toBe("");
  expect(
    mock.mock.calls.filter(
      ([command]) =>
        command === "add_evidence" || command === "add_plan_evidence",
    ),
  ).toHaveLength(0);
});

test("Show more evidence reads one more page and lists it after the first", async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  const mock = vi.mocked(invoke);
  mock.mockClear();
  const record = (name: string) => ({
    id: name,
    kind: "branch",
    name,
    value: "main",
    editing_agent: null,
    created_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
  });
  mock.mockImplementation(async (command, args) => {
    if (command !== "ticket_evidence_page") return undefined;
    const items =
      (args as { offset: number }).offset === 0
        ? Array.from({ length: 50 }, (_, index) => record(`first-${index}`))
        : [record("second-0")];
    return { items, total: 51 };
  });
  render(<OpenEvidence reference="T-KQ9" />);
  expect(
    await screen.findByRole("list", {
      name: "Verifications & Git artifacts (51)",
    }),
  ).toBeTruthy();
  expect(screen.getByText("first-3")).toBeTruthy();
  expect(screen.queryByText("first-4")).toBeNull();
  const fold = await screen.findByRole("button", {
    name: "Show 47 more artifacts",
  });
  fireEvent.click(fold);
  await screen.findByText("first-49");
  expect(
    screen.getByRole("button", { name: "Show fewer artifacts" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Show more evidence" }));
  await screen.findByText("second-0");
  expect(screen.getByText("first-0")).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Show more evidence" }),
  ).toBeNull();
  expect(
    mock.mock.calls.filter(([command]) => command === "ticket_evidence_page"),
  ).toHaveLength(2);
});

test("caps Verifications & Git artifacts at 4 and toggles Show N more artifacts", async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  const mock = vi.mocked(invoke);
  mock.mockClear();
  const record = (index: number) => ({
    id: `ev-${index}`,
    kind: index % 2 === 0 ? "verification" : "branch",
    name: `Artifact ${index + 1}`,
    value:
      index % 2 === 0
        ? `Passed check ${index + 1}`
        : `feat/branch-${index + 1}`,
    editing_agent: null,
    created_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
  });
  mock.mockImplementation(async (command) =>
    command === "ticket_evidence_page"
      ? { items: Array.from({ length: 6 }, (_, i) => record(i)), total: 6 }
      : undefined,
  );
  const { container } = render(
    <div className="ticket-detail" data-width="max-480">
      <OpenEvidence reference="T-KQ10" />
    </div>,
  );
  expect(
    await screen.findByRole("list", {
      name: "Verifications & Git artifacts (6)",
    }),
  ).toBeTruthy();
  expect(container.querySelector(".evidence-proof-tray")).not.toBeNull();
  expect(screen.getByText("Artifact 4")).toBeTruthy();
  expect(screen.queryByText("Artifact 5")).toBeNull();
  const toggle = screen.getByRole("button", { name: "Show 2 more artifacts" });
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByText("Artifact 5")).toBeTruthy();
  expect(screen.getByText("Artifact 6")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Show fewer artifacts" }));
  expect(screen.queryByText("Artifact 5")).toBeNull();
});

test("right-clicking a linked PR row opens its shared actions menu", async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  const mock = vi.mocked(invoke);
  mock.mockClear();
  let deleted = false;
  mock.mockImplementation(async (command) => {
    if (command === "ticket_evidence_page")
      return deleted
        ? { items: [], total: 0, pull_requests: [] }
        : {
            items: [],
            total: 1,
            pull_requests: [
              {
                key: { repository: "acme/app", number: 12 },
                evidence: [
                  {
                    id: "pr-1",
                    kind: "pull_request",
                    name: "Fix login",
                    value: "https://github.com/acme/app/pull/12",
                    editing_agent: null,
                    created_at: "2026-01-01T00:00:00Z",
                    updated_at: "2026-01-01T00:00:00Z",
                  },
                ],
              },
            ],
          };
    if (command === "delete_evidence") {
      deleted = true;
      return undefined;
    }
    return undefined;
  });
  const view = render(<OpenEvidence reference="T-KQ11" />);
  const row = (
    await screen.findByRole("button", { name: "Open Fix login on GitHub" })
  ).closest("li")!;
  fireEvent.contextMenu(row);
  const menu = await screen.findByRole("menu", {
    name: "acme/app #12 actions",
  });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Edit…", "Copy link", "Delete"]);
  expect(within(menu).getAllByRole("separator")).toHaveLength(1);
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Delete" }));
  await waitFor(() => expect(screen.queryByText("acme/app #12")).toBeNull());
  view.unmount();
});
