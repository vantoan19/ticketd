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
import { afterEach, describe, expect, test, vi } from "vitest";
import { TerminalTabView } from "@/features/tabs/terminal/TerminalTabView";
import {
  TerminalTabIcon,
  readTerminalTheme,
  terminalTabTooltip,
  type XtermHandle,
  type XtermHandleFactory,
} from "@/features/tabs/terminal";
import type {
  MainObjectOwner,
  TerminalClient,
  TerminalEventHandler,
  TerminalInfo,
} from "@/lib/api/terminal";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function createFakeXterm() {
  const writes: string[] = [];
  let dataListener: ((data: string) => void) | null = null;
  let oscListener: ((payload: string) => void) | null = null;
  let resetCount = 0;
  let focusCount = 0;
  let disposed = false;

  const factory: XtermHandleFactory = () => {
    const handle: XtermHandle = {
      cols: 90,
      rows: 28,
      write(data) {
        const text =
          typeof data === "string" ? data : new TextDecoder().decode(data);
        writes.push(text);
      },
      reset() {
        resetCount += 1;
      },
      focus() {
        focusCount += 1;
      },
      fit() {
        return { cols: 90, rows: 28 };
      },
      setTheme() {},
      hasSelection() {
        return false;
      },
      getSelection() {
        return "";
      },
      paste() {},
      onData(listener) {
        dataListener = listener;
        return () => {
          dataListener = null;
        };
      },
      attachCustomKeyEventHandler() {},
      registerOsc133Handler(handler) {
        oscListener = handler;
        return () => {
          oscListener = null;
        };
      },
      dispose() {
        disposed = true;
      },
    };
    return handle;
  };

  return {
    factory,
    writes,
    emitInput: (data: string) => dataListener?.(data),
    emitOsc133: (payload: string) => oscListener?.(payload),
    getResetCount: () => resetCount,
    getFocusCount: () => focusCount,
    isDisposed: () => disposed,
  };
}

function createMockTerminalClient(initialInfo: TerminalInfo) {
  let handler: TerminalEventHandler | null = null;
  let current = { ...initialInfo };

  const client: TerminalClient = {
    resolveFolder: vi.fn(),
    spawn: vi.fn(async (_owner, _options, onEvent) => {
      handler = onEvent;
      return current;
    }),
    attach: vi.fn(async (_id, onEvent) => {
      handler = onEvent;
      return current;
    }),
    write: vi.fn(async () => {}),
    resize: vi.fn(async () => {}),
    close: vi.fn(async () => true),
    restart: vi.fn(async (_id, _cols, _rows, onEvent) => {
      handler = onEvent;
      current = {
        ...current,
        title: current.shell_name,
        status: { kind: "running" },
      };
      return current;
    }),
    list: vi.fn(async () => [current]),
    setHidden: vi.fn(async (_id, hidden) => {
      current = { ...current, hidden_from_agents: hidden };
      return current;
    }),
    runningForOwner: vi.fn(async () =>
      current.status.kind === "running" ? [current] : [],
    ),
    closeOwner: vi.fn(async () => 0),
    runningInFolder: vi.fn(async () => []),
    closeInFolder: vi.fn(async () => 0),
    readOutput: vi.fn(),
    settings: vi.fn(async () => ({ default_folder: null })),
    setSettings: vi.fn(async (settings) => settings),
  };

  return {
    client,
    emit: (event: Parameters<TerminalEventHandler>[0]) => {
      act(() => {
        handler?.(event);
      });
    },
  };
}

const owner: MainObjectOwner = { kind: "chat", id: "chat-1" };
const baseInfo: TerminalInfo = {
  id: "term-1",
  owner,
  folder: "/Users/dev/project",
  shell_name: "zsh",
  title: "zsh",
  status: { kind: "running" },
  hidden_from_agents: false,
  order: 1,
};

describe("TerminalTabView", () => {
  test("spawns PTY, streams base64 output, forwards input, updates title and footer", async () => {
    const fakeXterm = createFakeXterm();
    const mock = createMockTerminalClient(baseInfo);
    const onInfoChange = vi.fn();

    render(
      <TerminalTabView
        owner={owner}
        active
        client={mock.client}
        createHandle={fakeXterm.factory}
        onInfoChange={onInfoChange}
      />,
    );

    await waitFor(() => {
      expect(mock.client.spawn).toHaveBeenCalledWith(
        owner,
        { folderOverride: null, cols: 90, rows: 28 },
        expect.any(Function),
      );
    });

    expect(screen.getByText("~/project")).toBeTruthy();
    expect(screen.getByText("zsh")).toBeTruthy();

    // Base64 output decodes into xterm writes
    mock.emit({
      kind: "output",
      id: "term-1",
      data_base64: btoa("hello world\r\n"),
    });
    expect(fakeXterm.writes).toEqual(["hello world\r\n"]);

    // User typing sends raw data over terminal_write
    fakeXterm.emitInput("ls\r");
    expect(mock.client.write).toHaveBeenCalledWith("term-1", "ls\r", false);

    // Title updates track running command and return to shell name
    mock.emit({ kind: "title", id: "term-1", title: "npm run dev" });
    expect(onInfoChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ title: "npm run dev" }),
      false,
    );

    // Failed command via OSC 133 marks failed while keeping footer & prompt usable
    act(() => {
      fakeXterm.emitOsc133("D;1");
    });
    expect(onInfoChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ status: { kind: "running" } }),
      true,
    );
    expect(screen.getByText("~/project")).toBeTruthy();
  });

  test("auto-closes tab when shell exits with code 0", async () => {
    const fakeXterm = createFakeXterm();
    const mock = createMockTerminalClient(baseInfo);
    const onAutoClose = vi.fn();

    render(
      <TerminalTabView
        owner={owner}
        active
        client={mock.client}
        createHandle={fakeXterm.factory}
        onAutoClose={onAutoClose}
      />,
    );

    await waitFor(() => expect(mock.client.spawn).toHaveBeenCalledTimes(1));

    mock.emit({ kind: "exit", id: "term-1", code: 0 });
    expect(onAutoClose).toHaveBeenCalledTimes(1);
    expect(onAutoClose).toHaveBeenCalledWith("term-1");
  });

  test("shows exit banner with Restart on nonzero shell exit and hides footer", async () => {
    const fakeXterm = createFakeXterm();
    const mock = createMockTerminalClient(baseInfo);
    const onAutoClose = vi.fn();

    render(
      <TerminalTabView
        owner={owner}
        active
        client={mock.client}
        createHandle={fakeXterm.factory}
        onAutoClose={onAutoClose}
      />,
    );

    await waitFor(() => expect(mock.client.spawn).toHaveBeenCalledTimes(1));

    mock.emit({ kind: "exit", id: "term-1", code: 2 });
    expect(onAutoClose).not.toHaveBeenCalled();
    expect(
      screen.getByText(
        "The shell stopped with code 2. Its output is kept until you restart it.",
      ),
    ).toBeTruthy();
    expect(screen.queryByText("~/project")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Restart" }));
    await waitFor(() => {
      expect(mock.client.restart).toHaveBeenCalledWith(
        "term-1",
        90,
        28,
        expect.any(Function),
      );
    });
    expect(fakeXterm.getResetCount()).toBe(1);
    expect(
      screen.queryByText(
        "The shell stopped with code 2. Its output is kept until you restart it.",
      ),
    ).toBeNull();
    expect(screen.getByText("~/project")).toBeTruthy();
  });

  test("failed restart keeps the previous output and Retry starts a fresh shell", async () => {
    const fakeXterm = createFakeXterm();
    const mock = createMockTerminalClient(baseInfo);
    vi.mocked(mock.client.restart).mockRejectedValueOnce(
      new Error("folder unavailable"),
    );
    render(
      <TerminalTabView
        owner={owner}
        active
        client={mock.client}
        createHandle={fakeXterm.factory}
      />,
    );
    await screen.findByText("~/project");
    mock.emit({
      kind: "output",
      id: "term-1",
      data_base64: btoa("Previous output\r\n"),
    });
    mock.emit({ kind: "exit", id: "term-1", code: 2 });

    fireEvent.click(screen.getByRole("button", { name: "Restart" }));
    const failure = await screen.findByRole("alert");
    expect(fakeXterm.getResetCount()).toBe(0);

    fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
    await screen.findByText("~/project");
    expect(mock.client.restart).toHaveBeenCalledTimes(2);
    expect(mock.client.write).not.toHaveBeenCalled();
    expect(fakeXterm.getResetCount()).toBe(1);
  });

  test("unmounting keeps shell running and remounting reattaches via terminal_attach", async () => {
    const fakeXterm = createFakeXterm();
    const mock = createMockTerminalClient(baseInfo);

    const { unmount } = render(
      <TerminalTabView
        owner={owner}
        terminalId="term-1"
        active
        client={mock.client}
        createHandle={fakeXterm.factory}
      />,
    );

    await waitFor(() =>
      expect(mock.client.attach).toHaveBeenCalledWith(
        "term-1",
        expect.any(Function),
      ),
    );
    unmount();
    expect(mock.client.close).not.toHaveBeenCalled();
    expect(fakeXterm.isDisposed()).toBe(true);
  });

  test("a shell that finishes starting after its tab is gone is closed, not left running", async () => {
    const fakeXterm = createFakeXterm();
    const mock = createMockTerminalClient(baseInfo);
    let finishSpawn: (info: TerminalInfo) => void = () => {};
    vi.mocked(mock.client.spawn).mockImplementationOnce(
      () =>
        new Promise<TerminalInfo>((resolve) => {
          finishSpawn = resolve;
        }),
    );

    const { unmount } = render(
      <TerminalTabView
        owner={owner}
        active
        client={mock.client}
        createHandle={fakeXterm.factory}
      />,
    );
    await waitFor(() => expect(mock.client.spawn).toHaveBeenCalled());
    unmount();
    await act(async () => {
      finishSpawn({ ...baseInfo, id: "term-late" });
    });

    expect(mock.client.close).toHaveBeenCalledWith("term-late");
  });

  test("shows Hidden from agents in footer, tooltip, and crossed-eye tab icon", async () => {
    const fakeXterm = createFakeXterm();
    const mock = createMockTerminalClient({
      ...baseInfo,
      hidden_from_agents: true,
    });

    const { container } = render(
      <>
        <TerminalTabIcon running failed={false} hidden />
        <TerminalTabView
          owner={owner}
          active
          hiddenFromAgents
          client={mock.client}
          createHandle={fakeXterm.factory}
        />
      </>,
    );

    await waitFor(() => expect(mock.client.spawn).toHaveBeenCalledTimes(1));
    expect(screen.getByText("Hidden from agents")).toBeTruthy();
    expect(screen.queryByText("zsh")).toBeNull();
    expect(container.querySelector("[data-terminal-hidden-icon]")).toBeTruthy();
    expect(container.querySelector("[data-terminal-running-dot]")).toBeTruthy();
    expect(container.querySelector("[data-terminal-shell-icon]")).toBeNull();

    expect(
      terminalTabTooltip({
        title: "psql",
        folder: "/Users/dev/project",
        hiddenFromAgents: true,
        running: true,
        failed: false,
      }),
    ).toBe("psql · Hidden from agents · Running · ~/project");
  });

  test("renders hidden badge outside term-tab-symbol when both failed and hidden, and maps dark ANSI black to --surface", () => {
    const { container } = render(
      <TerminalTabIcon running={false} failed hidden />,
    );
    const symbol = container.querySelector(".term-tab-symbol");
    const badge = container.querySelector(".term-tab-hidden-badge");
    expect(symbol?.querySelector("[data-terminal-error-icon]")).toBeTruthy();
    expect(badge).toBeTruthy();
    expect(symbol?.contains(badge)).toBe(false);

    const darkHost = document.createElement("div");
    darkHost.setAttribute("data-theme-preview", "dark");
    darkHost.style.setProperty("--background", "#0a0a0a");
    darkHost.style.setProperty("--surface", "#141414");
    darkHost.style.setProperty("--foreground", "#ededed");
    document.body.appendChild(darkHost);
    try {
      const darkTheme = readTerminalTheme(darkHost);
      expect(darkTheme.black).toBe("#141414");
      expect(darkTheme.foreground).toBe("#ededed");
    } finally {
      darkHost.remove();
    }
  });

  test("preserves describeFailure details behind FailureDetails when spawn fails", async () => {
    const fakeXterm = createFakeXterm();
    const mock = createMockTerminalClient(baseInfo);
    vi.mocked(mock.client.spawn).mockRejectedValueOnce({
      code: "failed",
      message: "PTY spawn failed: ENOENT /bin/missing-shell",
    });

    render(
      <TerminalTabView
        owner={owner}
        active
        client={mock.client}
        createHandle={fakeXterm.factory}
      />,
    );

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).not.toContain("ENOENT /bin/missing-shell");
    fireEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(
      await screen.findByText("PTY spawn failed: ENOENT /bin/missing-shell"),
    ).toBeTruthy();
  });
});
