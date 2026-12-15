// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { ChatActionsMenu } from "@/features/chats/ChatActionsMenu";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import {
  DEFAULT_TRANSCRIPT_DETAIL,
  TRANSCRIPT_DETAIL_KEY,
  getTranscriptDetail,
  setTranscriptDetail,
  useTranscriptDetail,
} from "@/features/chats/transcript-detail";

afterEach(() => {
  cleanup();
  localStorage.clear();
});

function Probe() {
  const detail = useTranscriptDetail();
  return <span data-testid="detail">{detail}</span>;
}

test("transcript-detail defaults to standard, persists to localStorage, and handles corrupt values", () => {
  expect(DEFAULT_TRANSCRIPT_DETAIL).toBe("standard");
  expect(getTranscriptDetail()).toBe("standard");

  localStorage.setItem(TRANSCRIPT_DETAIL_KEY, "invalid-value");
  expect(getTranscriptDetail()).toBe("standard");

  const { unmount } = render(<Probe />);
  expect(screen.getByTestId("detail").textContent).toBe("standard");

  act(() => setTranscriptDetail("verbose"));
  expect(screen.getByTestId("detail").textContent).toBe("verbose");
  expect(localStorage.getItem(TRANSCRIPT_DETAIL_KEY)).toBe("verbose");

  unmount();
  render(<Probe />);
  expect(screen.getByTestId("detail").textContent).toBe("verbose");
});

test("transcript-detail syncs cross-window storage updates to all active subscribers", () => {
  render(
    <>
      <Probe />
      <Probe />
    </>,
  );
  const probes = screen.getAllByTestId("detail");
  expect(probes.map((node) => node.textContent)).toEqual([
    "standard",
    "standard",
  ]);

  localStorage.setItem(TRANSCRIPT_DETAIL_KEY, "summary");
  act(() => {
    window.dispatchEvent(
      new StorageEvent("storage", {
        key: TRANSCRIPT_DETAIL_KEY,
        newValue: "summary",
      }),
    );
  });

  expect(probes.map((node) => node.textContent)).toEqual([
    "summary",
    "summary",
  ]);
});

test("ChatActionsMenu renders persisted Transcript detail radio group in header mode", async () => {
  const client = createMockChatClient();
  const chat = {
    id: "c1",
    title: "Limiter",
    retention: "active" as const,
    muted: false,
    pinned: false,
    unseen: false,
  };
  const ui = () => (
    <ChatClientContext value={client}>
      <ChatActionsMenu chat={chat} label="Chat actions" onResult={() => {}} />
    </ChatClientContext>
  );

  const { unmount } = render(ui());
  fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
    key: "Enter",
  });
  await act(async () => {});

  expect(screen.getByText("Transcript detail")).toBeTruthy();
  const summary = screen.getByRole("menuitemradio", { name: "Summary" });
  const standard = screen.getByRole("menuitemradio", {
    name: "Standard (default)",
  });
  const verbose = screen.getByRole("menuitemradio", { name: "Verbose" });

  expect(standard.getAttribute("aria-checked")).toBe("true");
  expect(summary.getAttribute("aria-checked")).toBe("false");
  expect(verbose.getAttribute("aria-checked")).toBe("false");

  fireEvent.click(verbose);
  expect(getTranscriptDetail()).toBe("verbose");

  unmount();
  render(ui());
  fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
    key: "Enter",
  });
  await act(async () => {});
  expect(
    screen
      .getByRole("menuitemradio", { name: "Verbose" })
      .getAttribute("aria-checked"),
  ).toBe("true");
});

test("ChatActionsMenu hides Transcript detail radio group on list row actions", async () => {
  const client = createMockChatClient();
  render(
    <ChatClientContext value={client}>
      <ChatActionsMenu
        rowAction
        chat={{
          id: "c1",
          title: "Limiter",
          retention: "active",
          muted: false,
          pinned: false,
          unseen: false,
        }}
        label="Chat actions"
        onResult={() => {}}
      />
    </ChatClientContext>,
  );
  fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
    key: "Enter",
  });
  await act(async () => {});
  expect(screen.queryByRole("menuitemradio")).toBeNull();
});
