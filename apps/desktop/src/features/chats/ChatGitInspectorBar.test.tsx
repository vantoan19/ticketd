// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, test, vi } from "vitest";
import { ChatGitInspectorBar } from "@/features/chats/ChatGitInspectorBar";
import { ChatClientContext } from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";

function gitChat(id = "c-git") {
  return chatState({
    id,
    title: "Git branch chat",
    folder: {
      path: "/repo/ticketd",
      missing: false,
      managed: false,
      branch: { kind: "branch", name: "chat-7277" },
    },
  });
}

afterEach(() => {
  cleanup();
});

describe("ChatGitInspectorBar", () => {
  test("renders nothing when the folder is not a git repository", async () => {
    const client = createMockChatClient();
    const chat = chatState({
      id: "c-nongit",
      title: "Plain folder chat",
      folder: { path: "/tmp/plain", missing: false, managed: false },
    });
    const { container } = render(
      <ChatClientContext.Provider value={client}>
        <ChatGitInspectorBar chat={chat} />
      </ChatClientContext.Provider>,
    );
    await waitFor(() => {
      expect(container.querySelector(".git-inspect-bar")).toBeNull();
    });
  });

  test("keeps file switcher focus when Git status finishes loading", async () => {
    const user = userEvent.setup();
    const chat = gitChat();
    const client = createMockChatClient({ chats: [{ chat }] });
    const readStatus = client.gitStatus;
    let finishLoading!: () => void;
    const loading = new Promise<void>((resolve) => {
      finishLoading = resolve;
    });
    vi.spyOn(client, "gitStatus").mockImplementationOnce(async (id) => {
      await loading;
      return readStatus(id);
    });

    render(
      <ChatClientContext.Provider value={client}>
        <ChatGitInspectorBar
          chat={chat}
          fileSwitcher={<button type="button">storage.rs</button>}
        />
      </ChatClientContext.Provider>,
    );

    const file = screen.getByRole("button", { name: "storage.rs" });
    await user.tab();
    expect(document.activeElement).toBe(file);

    finishLoading();
    await screen.findByText("chat-7277");
    expect(screen.getByRole("button", { name: "storage.rs" })).toBe(file);
    expect(document.activeElement).toBe(file);
  });

  test("shows later working tree changes after the initial Git status settles", async () => {
    const chat = gitChat();
    const client = createMockChatClient({ chats: [{ chat }] });
    client.setGitStatus(chat.id, { dirty_count: 1 });
    const renderBar = (refreshToken: number) => (
      <ChatClientContext.Provider value={client}>
        <ChatGitInspectorBar chat={chat} refreshToken={refreshToken} />
      </ChatClientContext.Provider>
    );
    const { rerender } = render(renderBar(0));
    await screen.findByText("1 changed");

    client.setGitStatus(chat.id, { dirty_count: 2 });
    rerender(renderBar(1));
    expect(await screen.findByText("2 changed")).toBeTruthy();
  });

  test("shows branch telemetry and opens commit drawer with typographic minus summary", async () => {
    const user = userEvent.setup();
    const chat = gitChat();
    const client = createMockChatClient({
      chats: [{ chat }],
      gitStatus: {
        "c-git": {
          is_git_repo: true,
          branch: "chat-7277",
          detached: false,
          ahead: 2,
          behind: 0,
          dirty_count: 2,
          staged_count: 1,
          dirty_added: 21,
          dirty_removed: 4,
          pr_url: "https://github.com/org/repo/compare/chat-7277?expand=1",
        },
      },
    });
    const onParentEscape = vi.fn();

    render(
      <ChatClientContext.Provider value={client}>
        <div
          onKeyDown={(event) => {
            if (event.key === "Escape") onParentEscape();
          }}
        >
          <ChatGitInspectorBar chat={chat} />
        </div>
      </ChatClientContext.Provider>,
    );

    await screen.findByText("chat-7277");
    expect(screen.getByText("↑2")).toBeTruthy();
    expect(screen.getByText("2 changed")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Commit…" }));
    const input = await screen.findByLabelText("Commit message");
    expect(screen.getByText("2 files · +21 \u22124")).toBeTruthy();

    await user.type(input, "feat: add git bar");
    const docEscape = vi.fn();
    const onDocKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") docEscape();
    };
    document.addEventListener("keydown", onDocKeyDown);
    fireEvent.keyDown(input, { key: "Escape" });
    document.removeEventListener("keydown", onDocKeyDown);

    expect(onParentEscape).not.toHaveBeenCalled();
    expect(docEscape).not.toHaveBeenCalled();
    await waitFor(() => {
      expect(screen.queryByLabelText("Commit message")).toBeNull();
    });

    const commitToggle = screen.getByRole("button", { name: "Commit…" });
    await user.click(commitToggle);
    expect(
      (await screen.findByLabelText<HTMLTextAreaElement>("Commit message"))
        .value,
    ).toBe("feat: add git bar");

    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(document.activeElement).toBe(commitToggle);
    await user.click(commitToggle);
    expect(
      (await screen.findByLabelText<HTMLTextAreaElement>("Commit message"))
        .value,
    ).toBe("feat: add git bar");
  });

  test("commits staged/dirty changes and updates bar with short SHA without pushing", async () => {
    const user = userEvent.setup();
    const chat = gitChat();
    const client = createMockChatClient({
      chats: [{ chat }],
      gitStatus: {
        "c-git": {
          is_git_repo: true,
          branch: "chat-7277",
          detached: false,
          ahead: 1,
          behind: 0,
          dirty_count: 2,
          staged_count: 0,
          pr_url: "https://github.com/org/repo/compare/chat-7277?expand=1",
        },
      },
    });
    const commitSpy = vi.spyOn(client, "gitCommit");

    render(
      <ChatClientContext.Provider value={client}>
        <ChatGitInspectorBar chat={chat} />
      </ChatClientContext.Provider>,
    );

    await screen.findByText("2 changed");
    await user.click(screen.getByRole("button", { name: "Commit…" }));

    const commitBtn = screen.getByRole("button", { name: "Commit" });
    expect((commitBtn as HTMLButtonElement).disabled).toBe(true);

    const input = screen.getByLabelText("Commit message");
    await user.type(input, "  Ship commit receipt  ");
    expect((commitBtn as HTMLButtonElement).disabled).toBe(false);

    await user.click(commitBtn);

    await waitFor(() => {
      expect(commitSpy).toHaveBeenCalledWith("c-git", "Ship commit receipt");
    });
    await screen.findByText(/^Committed /);
    expect(screen.getByText("↑2")).toBeTruthy();
    expect(screen.getByText("clean")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Commit…" })).toBeNull();
  });

  test("surfaces hook errors inline inside the commit drawer and preserves draft", async () => {
    const user = userEvent.setup();
    const chat = gitChat();
    const client = createMockChatClient({
      chats: [{ chat }],
      gitStatus: {
        "c-git": {
          is_git_repo: true,
          branch: "chat-7277",
          detached: false,
          ahead: 0,
          behind: 0,
          dirty_count: 1,
          staged_count: 0,
          pr_url: null,
        },
      },
    });
    vi.spyOn(client, "gitCommit").mockRejectedValueOnce(
      new Error("pre-commit hook failed: lint errors"),
    );

    render(
      <ChatClientContext.Provider value={client}>
        <ChatGitInspectorBar chat={chat} />
      </ChatClientContext.Provider>,
    );

    await user.click(await screen.findByRole("button", { name: "Commit…" }));
    const input =
      await screen.findByLabelText<HTMLTextAreaElement>("Commit message");
    await user.type(input, "wip: failing hook");
    await user.click(screen.getByRole("button", { name: "Commit" }));

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Couldn't commit changes");
    expect(alert.textContent).not.toContain("Couldn't Couldn");
    expect(
      screen.getByLabelText<HTMLTextAreaElement>("Commit message").value,
    ).toBe("wip: failing hook");
  });

  test("opens PR link from the inspector bar and reports errors cleanly", async () => {
    const user = userEvent.setup();
    const chat = gitChat();
    const client = createMockChatClient({
      chats: [{ chat }],
      gitStatus: {
        "c-git": {
          is_git_repo: true,
          branch: "chat-7277",
          detached: false,
          ahead: 2,
          behind: 0,
          dirty_count: 0,
          staged_count: 0,
          pr_url: "https://github.com/org/repo/compare/chat-7277?expand=1",
        },
      },
    });
    const openPrSpy = vi.spyOn(client, "gitOpenPr");

    render(
      <ChatClientContext.Provider value={client}>
        <ChatGitInspectorBar chat={chat} />
      </ChatClientContext.Provider>,
    );

    const prBtn = await screen.findByRole("button", { name: "Open PR ↗" });
    await user.click(prBtn);

    await waitFor(() => {
      expect(openPrSpy).toHaveBeenCalledWith("c-git", "chat-7277");
    });

    openPrSpy.mockRejectedValueOnce(new Error("No origin remote"));
    await user.click(prBtn);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Couldn't open the pull request");
    expect(alert.textContent).not.toContain("Couldn't Couldn");
  });

  test("falls back to changed file count without summing stale turns when dirty_added and dirty_removed are 0", async () => {
    const user = userEvent.setup();
    const chat = gitChat();
    const client = createMockChatClient({
      chats: [{ chat }],
      gitStatus: {
        "c-git": {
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
        },
      },
    });

    render(
      <ChatClientContext.Provider value={client}>
        <ChatGitInspectorBar chat={chat} />
      </ChatClientContext.Provider>,
    );

    await user.click(await screen.findByRole("button", { name: "Commit…" }));
    expect(screen.getByText("2 files changed")).toBeTruthy();
    expect(screen.queryByText(/\+18/)).toBeNull();
  });
});
