// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render as renderScreen,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import { ConnectorPermissions } from "./ConnectorPermissions";

import type { ReactElement } from "react";
import { TestReads } from "@/lib/workspace-reads/testing";
import { deferred } from "@/lib/workspace-reads/test-support";

function render(view: ReactElement) {
  return renderScreen(view, { wrapper: TestReads });
}

/** The line that says in words what the choices below add up to. */
const summary = () =>
  document.querySelector(".connector-tool-summary")?.textContent;

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

test("a remembered choice is dated and can be taken back for one tool", async () => {
  const key = {
    connector: "linear",
    tool: "list_issues",
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
  };
  const remembered = {
    ...key,
    description: "Read issues",
    choice: "allow",
    review: null,
    always_at: "2026-12-24T09:00:00Z",
    service_changed: false,
  };
  const added = {
    ...remembered,
    tool: "get_project",
    description: "Read a project",
    choice: "block",
    review: "new",
    always_at: null,
    service_changed: false,
  };
  vi.mocked(invoke)
    .mockResolvedValueOnce([remembered, added])
    .mockResolvedValueOnce([
      { ...remembered, choice: "ask", always_at: null },
      added,
    ])
    .mockResolvedValue([
      { ...remembered, choice: "ask", always_at: null },
      added,
    ]);
  render(<ConnectorPermissions connectorId="linear" />);
  fireEvent.click(await screen.findByRole("button", { name: "Read" }));
  expect(screen.getByText(/You chose Always allow in a Chat/)).toBeTruthy();
  expect(screen.getByText("Blocked until you choose.")).toBeTruthy();
  expect(summary()).toBe(
    "In your Chats, of the reads, 1 runs without asking and 1 is blocked.",
  );

  const row = within(screen.getByRole("radiogroup", { name: "Read issues" }));
  fireEvent.click(row.getByRole("radio", { name: "Ask" }));
  await waitFor(() =>
    expect(summary()).toBe(
      "In your Chats, of the reads, 1 asks first and 1 is blocked.",
    ),
  );
  expect(invoke).toHaveBeenCalledWith("choose_connector_tool_settings", {
    connectorId: "linear",
    kind: "read",
    choice: "ask",
    tool: key,
  });
  expect(screen.queryByText(/You chose Always allow in a Chat/)).toBeNull();
});

test("a newly discovered tool can be explicitly kept blocked", async () => {
  const key = {
    connector: "linear",
    tool: "list_issues",
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
  };
  const tool = {
    ...key,
    description: "Read issues",
    choice: "block",
    review: "new",
    always_at: null,
    service_changed: false,
  };
  vi.mocked(invoke)
    .mockResolvedValueOnce([tool])
    .mockResolvedValue([{ ...tool, review: null }]);

  render(<ConnectorPermissions connectorId="linear" />);
  fireEvent.click(await screen.findByRole("button", { name: "Read" }));
  const block = screen.getByRole("radio", { name: "Block" });
  fireEvent.click(block);
  await act(async () => {});

  expect(invoke).toHaveBeenCalledWith("choose_connector_tool_settings", {
    connectorId: "linear",
    kind: "read",
    choice: "block",
    tool: key,
  });
  expect(screen.queryByText("Blocked until you choose.")).toBeNull();
  expect(block.getAttribute("aria-checked")).toBe("true");
});

test("the summary says in words what agents may do as the choices change", async () => {
  const revision = "f4beea9b-038b-4cd0-a3b6-3591f68b0001";
  const tool = (name: string, kind: string, choice: string) => ({
    connector: "linear",
    tool: name,
    kind,
    revision,
    description: name,
    choice,
    review: null,
    always_at: null,
    service_changed: false,
  });
  let settings = [
    tool("Read an issue", "read", "allow"),
    tool("Change an issue", "change", "ask"),
    tool("Add a comment", "send", "ask"),
  ];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "choose_connector_tool_settings") {
      const {
        kind,
        choice,
        tool: only,
      } = args as {
        kind: string;
        choice: string;
        tool: { tool: string } | null;
      };
      settings = settings.map((setting) =>
        setting.kind === kind && (!only || only.tool === setting.tool)
          ? { ...setting, choice }
          : setting,
      );
    }
    return settings;
  });
  render(<ConnectorPermissions connectorId="linear" />);

  const group = await screen.findByRole("button", {
    name: "Choose for Send and change tools",
  });
  expect(summary()).toBe(
    "In your Chats, agents read without asking and ask before they send or change anything.",
  );
  const chooseForAll = async (name: string) => {
    fireEvent.keyDown(group, { key: "Enter" });
    fireEvent.click(await screen.findByRole("menuitemradio", { name }));
  };
  await chooseForAll("Allow");
  await waitFor(() =>
    expect(summary()).toBe(
      "In your Chats, agents read, send or change anything without asking.",
    ),
  );
  await chooseForAll("Block");
  await waitFor(() =>
    expect(summary()).toBe(
      "In your Chats, agents read without asking and can’t send or change anything.",
    ),
  );

  fireEvent.click(screen.getByRole("button", { name: "Send and change" }));
  const comment = within(
    screen.getByRole("radiogroup", { name: "Add a comment" }),
  );
  fireEvent.click(comment.getByRole("radio", { name: "Ask" }));
  await waitFor(() =>
    expect(summary()).toBe(
      "In your Chats, agents read without asking. Of the changes, 1 asks first and 1 is blocked.",
    ),
  );
});

test.each(["block", "allow"] as const)(
  "two quick permission choices ending in %s save in order and leave focus alone",
  async (lastChoice) => {
    const tool = {
      connector: "linear",
      tool: "list_issues",
      kind: "read",
      revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
      description: "Read issues",
      choice: "allow",
      review: null,
      always_at: null,
      service_changed: false,
    };
    const { promise: pending, resolve: finishSave } = deferred<void>();
    let settings = [tool];
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "choose_connector_tool_settings") {
        const { choice } = args as { choice: string };
        if (choice === "ask") await pending;
        settings = [{ ...tool, choice }];
      }
      return settings;
    });
    const writes = () =>
      vi
        .mocked(invoke)
        .mock.calls.filter(
          ([command]) => command === "choose_connector_tool_settings",
        );

    render(
      <>
        <ConnectorPermissions connectorId="linear" />
        <button type="button">Another control</button>
      </>,
    );
    fireEvent.click(await screen.findByRole("button", { name: "Read" }));
    const group = within(
      screen.getByRole("radiogroup", { name: "Read issues" }),
    );
    const ask = group.getByRole("radio", { name: "Ask" });
    const next = group.getByRole("radio", {
      name: lastChoice === "block" ? "Block" : "Allow",
    });
    ask.focus();
    fireEvent.click(ask);
    expect(document.activeElement).toBe(ask);
    expect(ask.hasAttribute("disabled")).toBe(false);
    expect(screen.getByRole("status").textContent).toBe(
      "Saving tool settings…",
    );

    next.focus();
    fireEvent.click(next);
    expect(document.activeElement).toBe(next);
    await act(async () => {});
    expect(writes()).toHaveLength(1);
    const other = screen.getByRole("button", { name: "Another control" });
    other.focus();
    await act(async () => finishSave());
    expect(
      writes().map(([, args]) => (args as { choice: string }).choice),
    ).toEqual(["ask", lastChoice]);
    expect(next.getAttribute("aria-checked")).toBe("true");
    expect(document.activeElement).toBe(other);
    expect(screen.getByRole("status").textContent).toBe("");
  },
);

test("the group names its pending and saved choices while a second choice is queued", async () => {
  const tool = {
    connector: "linear",
    tool: "list_issues",
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
    description: "Read issues",
    choice: "allow",
    review: null,
    always_at: null,
    service_changed: false,
  };
  const second = {
    ...tool,
    tool: "get_project",
    description: "Read a project",
    choice: "block",
  };
  const { promise: pending, resolve: finishSave } = deferred<void>();
  let settings = [tool, second];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "choose_connector_tool_settings") {
      const { choice } = args as { choice: string };
      if (choice === "ask") await pending;
      settings = [
        { ...tool, choice },
        { ...second, choice },
      ];
    }
    return settings;
  });
  render(<ConnectorPermissions connectorId="linear" />);
  const choice = await screen.findByRole("button", {
    name: "Choose for Read tools",
  });
  expect(
    screen.getByRole("button", {
      name: "Choose for Read tools",
      description: "Current choice: Mixed",
    }),
  ).toBe(choice);
  fireEvent.keyDown(choice, { key: "Enter" });
  const ask = await screen.findByRole("menuitemradio", { name: "Ask" });
  expect(ask.textContent).toContain("Shows you exactly what will be sent");
  fireEvent.click(ask);
  expect(
    screen.getByRole("button", {
      name: "Choose for Read tools",
      description: "Pending choice: Ask",
    }),
  ).toBe(choice);
  // The sentence says what agents can do now, so it waits for the save.
  expect(summary()).toBe(
    "In your Chats, of the reads, 1 runs without asking and 1 is blocked.",
  );
  fireEvent.keyDown(choice, { key: "Enter" });
  expect(
    screen.getByRole("menuitemradio", { name: "Ask", checked: true }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Allow" }));
  await act(async () => finishSave());
  expect(
    screen.getByRole("button", {
      name: "Choose for Read tools",
      description: "Current choice: Allow",
    }),
  ).toBe(choice);
  expect(document.activeElement).toBe(choice);
});

test("reopening a connector queues Block after earlier permission choices", async () => {
  const tool = {
    connector: "linear",
    tool: "list_issues",
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
    description: "Read issues",
    choice: "allow",
    review: null,
    always_at: null,
    service_changed: false,
  };
  const { promise: pending, resolve: finishSave } = deferred<void>();
  const started: string[] = [];
  let setting = tool;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "choose_connector_tool_settings") {
      const { choice } = args as { choice: string };
      started.push(choice);
      if (choice === "ask") await pending;
      setting = { ...tool, choice };
    }
    return [setting];
  });

  const screenView = render(<ConnectorPermissions connectorId="linear" />);
  fireEvent.click(await screen.findByRole("button", { name: "Read" }));
  fireEvent.click(screen.getByRole("radio", { name: "Ask" }));
  fireEvent.click(screen.getByRole("radio", { name: "Allow" }));
  screenView.rerender(<></>);
  screenView.rerender(<ConnectorPermissions connectorId="linear" />);
  fireEvent.click(await screen.findByRole("button", { name: "Read" }));
  fireEvent.click(screen.getByRole("radio", { name: "Block" }));
  await act(async () => {});
  expect(started).toEqual(["ask"]);

  await act(async () => finishSave());
  expect(started).toEqual(["ask", "allow", "block"]);
  expect(
    screen.getByRole("radio", { name: "Block", checked: true }),
  ).toBeTruthy();
});

test("a queued successful choice clears only the failure for the same tool", async () => {
  const tool = {
    connector: "linear",
    tool: "list_issues",
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
    description: "Read issues",
    choice: "allow",
    review: null,
    always_at: null,
    service_changed: false,
  };
  const second = {
    ...tool,
    tool: "get_project",
    description: "Read a project",
  };
  const { promise: pending, reject: failFirstSave } = deferred<void>();
  let settings = [tool, second];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "choose_connector_tool_settings") {
      const { choice, tool: changed } = args as {
        choice: string;
        tool: { tool: string };
      };
      if (choice === "ask") {
        if (changed.tool === tool.tool) await pending;
        throw {
          code: "workspace_locked",
          message: "Get project could not save",
        };
      }
      settings = settings.map((setting) =>
        setting.tool === changed.tool ? { ...setting, choice } : setting,
      );
    }
    return settings;
  });
  const screenView = render(<ConnectorPermissions connectorId="linear" />);
  fireEvent.click(await screen.findByRole("button", { name: "Read" }));
  const choose = (name: string, choice: string) =>
    fireEvent.click(
      within(screen.getByRole("radiogroup", { name })).getByRole("radio", {
        name: choice,
      }),
    );
  choose("Read a project", "Ask");
  choose("Read issues", "Ask");
  choose("Read issues", "Block");
  screenView.rerender(<></>);
  screenView.rerender(<ConnectorPermissions connectorId="linear" />);
  fireEvent.click(await screen.findByRole("button", { name: "Read" }));

  await act(async () =>
    failFirstSave({ code: "disk_full", message: "List issues could not save" }),
  );
  expect(screen.getByRole("alert").textContent).toContain(
    "Another ticketd operation is using the workspace.",
  );
  choose("Read a project", "Block");
  await act(async () => {});
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a successful group choice clears errors only for tools covered by the save", async () => {
  const read = {
    connector: "linear",
    tool: "list_issues",
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
    description: "Read issues",
    choice: "allow",
    review: null,
    always_at: null,
    service_changed: false,
  };
  const newRead = {
    ...read,
    tool: "get_project",
    description: "Read a project",
    choice: "block",
    review: "new",
  };
  const send = {
    ...read,
    tool: "send_comment",
    description: "Add a comment",
    kind: "send",
    choice: "ask",
  };
  const firstFailures = new Map([
    [send.tool, "workspace_read_only"],
    [newRead.tool, "disk_full"],
    [read.tool, "workspace_locked"],
  ]);
  let settings = [read, newRead, send];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "choose_connector_tool_settings") {
      const { choice, kind, tool } = args as {
        choice: string;
        kind: string;
        tool: { tool: string } | null;
      };
      if (tool) {
        const code = firstFailures.get(tool.tool);
        if (code) {
          firstFailures.delete(tool.tool);
          throw { code, message: "Tool choice could not save" };
        }
      }
      settings = settings.map((setting) => {
        const covered = tool
          ? setting.tool === tool.tool
          : setting.kind === kind && !setting.review;
        return covered ? { ...setting, choice, review: null } : setting;
      });
    }
    return settings;
  });
  render(<ConnectorPermissions connectorId="linear" />);
  const openSend = await screen.findByRole("button", {
    name: "Send and change",
  });
  const openRead = screen.getByRole("button", { name: "Read" });
  const choose = (name: string, choice: string) =>
    fireEvent.click(
      within(screen.getByRole("radiogroup", { name })).getByRole("radio", {
        name: choice,
      }),
    );
  fireEvent.click(openSend);
  choose("Add a comment", "Block");
  fireEvent.click(openRead);
  choose("Read a project", "Allow");
  choose("Read issues", "Ask");
  await act(async () => {});
  expect(screen.getByRole("alert").textContent).toContain(
    "Another ticketd operation is using the workspace.",
  );

  fireEvent.keyDown(
    screen.getByRole("button", { name: "Choose for Read tools" }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("menuitemradio", { name: "Ask" }));
  await act(async () => {});
  expect(screen.getByRole("alert").textContent).toContain("The disk is full");
  expect(screen.getByText("Blocked until you choose.")).toBeTruthy();

  choose("Read a project", "Ask");
  await act(async () => {});
  expect(screen.getByRole("alert").textContent).toContain(
    "The workspace is read-only",
  );
  fireEvent.click(openSend);
  choose("Add a comment", "Block");
  await act(async () => {});
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a tool the service changed says what to do, unless something else comes first", async () => {
  const tool = {
    connector: "atlassian",
    tool: "createJiraIssue",
    kind: "change",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
    description: "Create an issue",
    choice: "ask",
    review: null,
    always_at: null,
    service_changed: true,
  };
  vi.mocked(invoke).mockResolvedValue([tool]);
  const { unmount } = render(
    <ConnectorPermissions connectorId="atlassian" changedBy="Atlassian" />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Send and change" }),
  );
  expect(
    screen.getByText("Atlassian changed this tool. Connect again to use it."),
  ).toBeTruthy();
  unmount();

  render(<ConnectorPermissions connectorId="atlassian" />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Send and change" }),
  );
  expect(screen.queryByText(/Connect again to use it/)).toBeNull();
});
