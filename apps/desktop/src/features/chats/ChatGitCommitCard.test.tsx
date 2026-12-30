// @vitest-environment jsdom
import {
  cleanup,
  render,
  screen,
  waitFor,
  fireEvent,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, test, vi } from "vitest";
import {
  ChatGitCommitCard,
  ChatGitCommitCards,
} from "@/features/chats/ChatGitCommitCard";
import type { TurnGitCommit } from "@/features/chats/chat-git";
import { ChatClientContext } from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import type { Turn } from "@/features/chats/model";

const writeClipboard = vi.hoisted(() => vi.fn().mockResolvedValue(null));
vi.mock("@/lib/clipboard", () => ({
  writeClipboard,
}));

const sampleCommit: TurnGitCommit = {
  key: "commit-1",
  sha: "a4f2c91d8e0b3c1234567890abcdef1234567890",
  shortSha: "a4f2c91",
  branch: "chat-7277",
  detached: false,
  title: "Add WAL startup performance guard",
  body: "Sets busy_timeout and verifies startup path.",
  filesChanged: 3,
  added: 84,
  removed: 19,
  check: { status: "passed", label: "Checks passed" },
  diffTarget: {
    path: "src/storage.rs",
    title: "storage.rs",
    toolId: "tool-1",
  },
};

afterEach(() => {
  cleanup();
  writeClipboard.mockClear();
});

describe("ChatGitCommitCard", () => {
  test("shows a failed check and commit size before opening the commit with the keyboard", async () => {
    const user = userEvent.setup();
    render(
      <ChatClientContext.Provider value={createMockChatClient()}>
        <ChatGitCommitCard
          chatId="c-git"
          commit={{
            ...sampleCommit,
            check: { status: "failed", label: "npm test · 2 failed" },
          }}
        />
      </ChatClientContext.Provider>,
    );

    const row = screen.getByRole("button", {
      name: /Add WAL startup performance guard.*a4f2c91.*3 files.*Failed/,
      expanded: false,
    });
    expect(screen.queryByRole("button", { name: "Copy SHA" })).toBeNull();
    await user.tab();
    expect(document.activeElement).toBe(row);
    await user.keyboard("{Enter}");
    expect(screen.getByText("npm test · 2 failed")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Copy SHA" })).toBeTruthy();
    expect(document.activeElement).toBe(row);
  });

  test("distinguishes the commit branch, current checkout and unreported checks", () => {
    render(
      <ChatClientContext.Provider value={createMockChatClient()}>
        <ChatGitCommitCard
          chatId="c-git"
          commit={{ ...sampleCommit, check: null }}
          status={{
            is_git_repo: true,
            branch: "review-retries",
            detached: false,
            ahead: 1,
            behind: 0,
            dirty_count: 2,
            staged_count: 0,
            dirty_added: 0,
            dirty_removed: 0,
            pr_url: null,
          }}
        />
      </ChatClientContext.Provider>,
    );

    fireEvent.click(
      screen.getByRole("button", { name: /Add WAL startup performance guard/ }),
    );
    expect(screen.getByText("chat-7277")).toBeTruthy();
    expect(screen.queryByText("Checkout")).toBeNull();
    expect(screen.getByText("No checks reported")).toBeTruthy();
  });

  test("renders commit SHA pill, branch & ahead count, title/body, typographic minus diffstat, check dot, and actions", async () => {
    const user = userEvent.setup();
    const client = createMockChatClient();
    const openDiff = vi.fn();
    const openPrSpy = vi
      .spyOn(client, "gitOpenPr")
      .mockResolvedValueOnce(
        "https://github.com/org/repo/compare/chat-7277?expand=1",
      );

    render(
      <ChatClientContext.Provider value={client}>
        <ChatGitCommitCard
          chatId="c-git"
          commit={sampleCommit}
          status={{
            is_git_repo: true,
            branch: "chat-7277",
            detached: false,
            ahead: 2,
            behind: 0,
            dirty_count: 0,
            staged_count: 0,
            dirty_added: 0,
            dirty_removed: 0,
            pr_url: "https://github.com/org/repo/compare/chat-7277?expand=1",
          }}
          onOpenDiff={openDiff}
        />
      </ChatClientContext.Provider>,
    );

    await user.click(
      screen.getByRole("button", { name: /Add WAL startup performance guard/ }),
    );
    expect(screen.getByText("a4f2c91")).toBeTruthy();
    expect(screen.getByText("chat-7277")).toBeTruthy();
    expect(screen.getByText("↑2")).toBeTruthy();
    expect(screen.getByText("Add WAL startup performance guard")).toBeTruthy();
    expect(
      screen.getByText("Sets busy_timeout and verifies startup path."),
    ).toBeTruthy();

    expect(screen.getByText("+84 \u221219")).toBeTruthy();
    expect(screen.getByText("Checks passed")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "View diff" }));
    expect(openDiff).toHaveBeenCalledWith({
      path: "src/storage.rs",
      title: "storage.rs",
      toolId: "tool-1",
    });

    await user.click(screen.getByRole("button", { name: "Copy SHA" }));
    await waitFor(() => {
      expect(writeClipboard).toHaveBeenCalledWith(
        "a4f2c91d8e0b3c1234567890abcdef1234567890",
      );
    });
    expect(screen.getByRole("button", { name: "Copied" })).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Open PR ↗" }));
    await waitFor(() => {
      expect(openPrSpy).toHaveBeenCalledWith("c-git", "chat-7277");
    });
  });

  test("surfaces gitOpenPr rejection via inline FailureAlert", async () => {
    const user = userEvent.setup();
    const client = createMockChatClient();
    vi.spyOn(client, "gitOpenPr").mockRejectedValueOnce(
      new Error("Remote host unsupported"),
    );

    render(
      <ChatClientContext.Provider value={client}>
        <ChatGitCommitCard
          chatId="c-git"
          commit={sampleCommit}
          status={{
            is_git_repo: true,
            branch: "chat-7277",
            detached: false,
            ahead: 1,
            behind: 0,
            dirty_count: 0,
            staged_count: 0,
            dirty_added: 0,
            dirty_removed: 0,
            pr_url: null,
          }}
        />
      </ChatClientContext.Provider>,
    );

    await user.click(
      screen.getByRole("button", { name: /Add WAL startup performance guard/ }),
    );
    await user.click(screen.getByRole("button", { name: "Open PR ↗" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Couldn't open the pull request");
    expect(alert.textContent).not.toContain("Couldn't Couldn");
  });

  test("ChatGitCommitCards skips non-commit turns and uses turn first changed file fallback for View diff", async () => {
    const user = userEvent.setup();
    const chat = chatState({
      id: "c-turn",
      title: "Commit turn chat",
      folder: {
        path: "/repo/ticketd",
        missing: false,
        managed: false,
        branch: { kind: "branch", name: "chat-7277" },
      },
    });
    const client = createMockChatClient({
      chats: [{ chat }],
      gitStatus: {
        "c-turn": {
          is_git_repo: true,
          branch: "chat-7277",
          detached: false,
          ahead: 1,
          behind: 0,
          dirty_count: 0,
          staged_count: 0,
          pr_url: "https://github.com/org/repo/compare/chat-7277?expand=1",
        },
      },
    });
    const openDiff = vi.fn();

    const plainTurn: Turn = {
      key: "turn-plain",
      ids: [],
      live: false,
      unconfirmed: false,
      label: "Worked for 1s",
      rows: [],
      blocks: [],
      changes: [],
    };
    const { rerender } = render(
      <ChatClientContext.Provider value={client}>
        <ChatGitCommitCards
          chat={chat}
          turn={plainTurn}
          onOpenDiff={openDiff}
        />
      </ChatClientContext.Provider>,
    );
    expect(screen.queryByRole("article")).toBeNull();

    const commitTurn: Turn = {
      key: "turn-commit",
      ids: ["step-commit"],
      live: false,
      unconfirmed: false,
      label: "Worked for 4s",
      rows: [
        {
          kind: "step",
          key: "step-commit",
          step: {
            kind: "run",
            state: "done",
            target: 'git commit -m "chore: snapshot"',
            command: 'git commit -m "chore: snapshot"',
            output:
              "[chat-7277 b12c34d] chore: snapshot\n 1 file changed, 5 insertions(+), 1 deletion(-)",
            exit_code: 0,
            toolId: "step-commit",
          },
        },
      ],
      blocks: [],
      files: {
        id: "files-1",
        at: "2026-11-10T10:00:00Z",
        turn_id: "turn-commit",
        kind: "files",
        state: "ended",
        files: [
          {
            path: "src/main.rs",
            open_path: "/repo/ticketd/src/main.rs",
            kind: "modified",
            confirmed: true,
            added_lines: 5,
            removed_lines: 1,
          },
        ],
      },
      changes: [],
    };

    rerender(
      <ChatClientContext.Provider value={client}>
        <ChatGitCommitCards
          chat={chat}
          turn={commitTurn}
          onOpenDiff={openDiff}
        />
      </ChatClientContext.Provider>,
    );

    await screen.findByText("b12c34d");
    await user.click(screen.getByRole("button", { name: /chore: snapshot/ }));
    await user.click(screen.getByRole("button", { name: "View diff" }));
    expect(openDiff).toHaveBeenCalledWith({
      path: "/repo/ticketd/src/main.rs",
      title: "src/main.rs",
      toolId: "files-1",
    });
  });
});
