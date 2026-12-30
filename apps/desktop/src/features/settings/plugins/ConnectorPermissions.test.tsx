// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render as renderScreen,
  screen,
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
  };
  const added = {
    ...remembered,
    tool: "get_project",
    choice: "block",
    review: "new",
    always_at: null,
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
  expect(screen.getByText("New tool. Blocked until you choose.")).toBeTruthy();

  const row = within(screen.getByRole("radiogroup", { name: "List issues" }));
  fireEvent.click(row.getByRole("radio", { name: "Ask" }));
  expect(
    await screen.findByText(
      "In your Chats, 1 asks first and 1 is blocked out of 2 tools.",
    ),
  ).toBeTruthy();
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
  expect(screen.queryByText("New tool. Blocked until you choose.")).toBeNull();
  expect(block.getAttribute("aria-checked")).toBe("true");
});

test("the summary uses singular wording as a single tool changes permission", async () => {
  const tool = {
    connector: "linear",
    tool: "list_issues",
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
    description: "Read issues",
    choice: "allow",
    review: null,
    always_at: null,
  };
  vi.mocked(invoke)
    .mockResolvedValueOnce([tool])
    .mockResolvedValueOnce([{ ...tool, choice: "ask" }])
    .mockResolvedValue([{ ...tool, choice: "block" }]);

  render(<ConnectorPermissions connectorId="linear" />);
  expect(
    await screen.findByText(
      "In your Chats, 1 runs without asking out of 1 tool.",
    ),
  ).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Read" }));
  const row = within(screen.getByRole("radiogroup", { name: "List issues" }));
  fireEvent.click(row.getByRole("radio", { name: "Ask" }));
  expect(
    await screen.findByText("In your Chats, 1 asks first out of 1 tool."),
  ).toBeTruthy();

  fireEvent.click(row.getByRole("radio", { name: "Block" }));
  expect(
    await screen.findByText("In your Chats, 1 is blocked out of 1 tool."),
  ).toBeTruthy();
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
      screen.getByRole("radiogroup", { name: "List issues" }),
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
  };
  const second = { ...tool, tool: "get_project", choice: "block" };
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
  expect(ask.textContent).toContain("Shows the exact input first");
  fireEvent.click(ask);
  expect(
    screen.getByRole("button", {
      name: "Choose for Read tools",
      description: "Pending choice: Ask",
    }),
  ).toBe(choice);
  expect(
    screen.getByText("After saving, 2 ask first out of 2 tools."),
  ).toBeTruthy();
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
  };
  const second = { ...tool, tool: "get_project" };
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
  choose("Get project", "Ask");
  choose("List issues", "Ask");
  choose("List issues", "Block");
  screenView.rerender(<></>);
  screenView.rerender(<ConnectorPermissions connectorId="linear" />);
  fireEvent.click(await screen.findByRole("button", { name: "Read" }));

  await act(async () =>
    failFirstSave({ code: "disk_full", message: "List issues could not save" }),
  );
  expect(screen.getByRole("alert").textContent).toContain(
    "Another ticketd operation is using the workspace.",
  );
  choose("Get project", "Block");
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
  };
  const newRead = {
    ...read,
    tool: "get_project",
    choice: "block",
    review: "new",
  };
  const send = { ...read, tool: "send_comment", kind: "send", choice: "ask" };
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
  const openSend = await screen.findByRole("button", { name: "Send" });
  const openRead = screen.getByRole("button", { name: "Read" });
  const choose = (name: string, choice: string) =>
    fireEvent.click(
      within(screen.getByRole("radiogroup", { name })).getByRole("radio", {
        name: choice,
      }),
    );
  fireEvent.click(openSend);
  choose("Send comment", "Block");
  fireEvent.click(openRead);
  choose("Get project", "Allow");
  choose("List issues", "Ask");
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
  expect(screen.getByText("New tool. Blocked until you choose.")).toBeTruthy();

  choose("Get project", "Ask");
  await act(async () => {});
  expect(screen.getByRole("alert").textContent).toContain(
    "The workspace is read-only",
  );
  fireEvent.click(openSend);
  choose("Send comment", "Block");
  await act(async () => {});
  expect(screen.queryByRole("alert")).toBeNull();
});
