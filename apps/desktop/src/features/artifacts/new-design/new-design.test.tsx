// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  isInaccessible,
  render,
  renderHook,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useSyncExternalStore } from "react";
import { afterEach, expect, test, vi } from "vitest";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ChatClientContext } from "@/features/chats/client-core";
import type { ChatClient } from "@/features/chats/client";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";
import { TABS_PANEL_WIDTH_STORAGE_KEY } from "@/features/tabs/tabs-storage";
import { designNewRead } from "@/lib/api/design-new";
import { fillRead, useRead } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { NewAttemptViewer } from "../writing/NewAttemptViewer";
import { artifactAttemptRead } from "../writing/writing-reads";
import { TestReads } from "@/lib/workspace-reads/testing";
import { NewDesignPane } from "./NewDesignPane";
import { NewDesignHold } from "./NewDesignHold";
import { NewDesignRow } from "./NewDesignRow";
import { NewDesignStage } from "./NewDesignStage";
import { newDesignTarget, useNewDesignClosed } from "./new-design-tab";

afterEach(() => {
  cleanup();
  clearMocks();
});

test("the canvas before Send uses the same saved width as the incoming Chat tab", () => {
  const key = TABS_PANEL_WIDTH_STORAGE_KEY;
  const old = localStorage.getItem(key);
  try {
    localStorage.setItem(key, "564");
    const { rerender } = render(<NewDesignPane onClose={() => {}} />);
    const pane = screen.getByRole("complementary", { name: "New Design" });
    expect(pane.style.width).toBe("564px");
    rerender(<NewDesignPane canvasWidth={804} onClose={() => {}} />);
    expect(pane.style.width).toBe("432px");
    rerender(<NewDesignPane canvasWidth={1344} onClose={() => {}} />);
    expect(pane.style.width).toBe("564px");
  } finally {
    if (old === null) localStorage.removeItem(key);
    else localStorage.setItem(key, old);
  }
});

const started = {
  asked: false,
  title: null,
  attempt_id: null,
  artifact_id: null,
  screens: 0,
  stopped: false,
};

test("A New Design is an empty canvas until a screen is handed over", async () => {
  mockIPC((command) => (command === "design_new" ? started : null));
  render(
    <TestReads>
      <NewDesignStage
        chatId="chat-1"
        onTitle={() => {}}
        onSaved={() => {}}
        onDiscarded={() => {}}
      />
    </TestReads>,
  );
  expect(await screen.findByText("Your screens will appear here")).toBeTruthy();
});

test("After the request, the empty canvas says the tab can be closed", async () => {
  mockIPC((command) =>
    command === "design_new" ? { ...started, asked: true } : null,
  );
  render(
    <TestReads>
      <NewDesignStage
        chatId="chat-1"
        onTitle={() => {}}
        onSaved={() => {}}
        onDiscarded={() => {}}
      />
    </TestReads>,
  );
  expect(
    await screen.findByText("You can close this tab before work starts."),
  ).toBeTruthy();
});

test("The saved Design takes the tab over with the name the Agent gave it", async () => {
  mockIPC((command) =>
    command === "design_new"
      ? { ...started, title: "Gift cards", artifact_id: "art-1" }
      : null,
  );
  const saved = vi.fn();
  const named = vi.fn();
  render(
    <TestReads>
      <NewDesignStage
        chatId="chat-1"
        onTitle={named}
        onSaved={saved}
        onDiscarded={() => {}}
      />
    </TestReads>,
  );
  await waitFor(() =>
    expect(saved).toHaveBeenCalledWith("art-1", "Gift cards"),
  );
  expect(named).toHaveBeenCalledWith("Gift cards");
});

test("New Design in the same Chat opens an empty tab beside the previous Design", async () => {
  const chatId = "chat-repeat-design";
  const previous = {
    ...started,
    asked: true,
    title: "Gift cards",
    artifact_id: "art-1",
  };
  const stale = deferred<typeof previous>();
  const readPrevious = vi.fn(() => stale.promise);
  const close = vi.fn(() => true);
  let hasStarted = false;
  mockIPC((command) => {
    if (command === "design_new_start") hasStarted = true;
    if (command === "design_new") return hasStarted ? started : readPrevious();
    if (command === "design_new_close") return close();
    return null;
  });
  const signal = fakeChangeSignal();
  const store = createOwnerTabsRegistry().forOwner({
    kind: "chat",
    id: chatId,
  });
  store.open({
    kind: "record",
    recordKind: "artifact",
    id: "art-1",
    title: "Gift cards",
  });

  function ChatDesignTabs() {
    const tabs = useSyncExternalStore(store.subscribe, store.snapshot);
    useNewDesignClosed(store, () => {});
    // Keep a reader mounted so its pre-start refresh can answer late.
    useRead(designNewRead, chatId);
    const draft = tabs.open.find((tab) => tab.kind === "new-design");
    return (
      <>
        <DropdownMenu>
          <DropdownMenuTrigger>New tab</DropdownMenuTrigger>
          <DropdownMenuContent>
            <NewDesignRow chatId={chatId} store={store} />
          </DropdownMenuContent>
        </DropdownMenu>
        {draft && (
          <NewDesignStage
            chatId={chatId}
            onTitle={() => {}}
            onSaved={(id, title) =>
              store.replace(draft.key, {
                kind: "record",
                recordKind: "artifact",
                id,
                title,
              })
            }
            onDiscarded={() => store.close(draft.key)}
          />
        )}
      </>
    );
  }

  render(
    <TestReads
      primed={{ fills: [fillRead(designNewRead, chatId, previous)] }}
      signal={signal}
    >
      <ChatDesignTabs />
    </TestReads>,
  );
  act(() => signal.change());
  await waitFor(() => expect(readPrevious).toHaveBeenCalled());
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: "New tab" }));
  await user.click(await screen.findByRole("menuitem", { name: "New Design" }));
  await screen.findByText("Describe what you want in Chat.");
  await act(async () => stale.resolve(previous));
  expect(store.snapshot().open).toMatchObject([
    { kind: "record", id: "art-1", title: "Gift cards" },
    { kind: "new-design", title: "New Design" },
  ]);
  expect(close).not.toHaveBeenCalled();
});

/** A Chat client whose one Chat has this activity. */
function chatClient(activity: string, send: () => Promise<void>) {
  const opened = { cursor: 0, chat: { id: "chat-1", activity }, items: [] };
  return {
    send,
    openChat: vi.fn(async () => opened),
    subscribe: () => () => {},
  };
}

const stopped = {
  ...started,
  asked: true,
  attempt_id: "try-1",
  screens: 2,
  stopped: true,
};

test("A New Design stopped after its first screens goes on with Continue", async () => {
  mockIPC((command) => (command === "design_new" ? stopped : null));
  const send = vi.fn(async () => {});
  render(
    <TestReads>
      <ChatClientContext
        value={chatClient("idle", send) as unknown as ChatClient}
      >
        <NewDesignHold chatId="chat-1" />
      </ChatClientContext>
    </TestReads>,
  );
  await userEvent.click(
    await screen.findByRole("button", { name: "Continue" }),
  );
  expect(screen.getByText("Stopped after 2 screens")).toBeTruthy();
  expect(send).toHaveBeenCalledWith(
    "chat-1",
    "Continue with the remaining screens.",
  );
});

test("Continue waits until the Chat's turn has ended", async () => {
  mockIPC((command) => (command === "design_new" ? stopped : null));
  const client = chatClient("working", async () => {});
  render(
    <TestReads>
      <ChatClientContext value={client as unknown as ChatClient}>
        <NewDesignHold chatId="chat-1" />
      </ChatClientContext>
    </TestReads>,
  );
  await waitFor(() => expect(client.openChat).toHaveBeenCalled());
  expect(screen.queryByRole("button", { name: "Continue" })).toBeNull();
});

test.each([
  [true, 1],
  [false, 0],
])(
  "Closing the tab says no Artifact was created only when nothing was made (%s)",
  async (nothing, said) => {
    const closed: unknown[] = [];
    mockIPC((command, args) => {
      if (command !== "design_new_close") return null;
      closed.push(args);
      return nothing;
    });
    const store = createOwnerTabsRegistry().forOwner({
      kind: "chat",
      id: "chat-1",
    });
    const key = store.open(newDesignTarget("chat-1"), { keep: true });
    const onNothingMade = vi.fn();
    renderHook(() => useNewDesignClosed(store, onNothingMade));
    store.close(key);
    await waitFor(() => expect(closed).toEqual([{ chatId: "chat-1" }]));
    await waitFor(() => expect(onNothingMade).toHaveBeenCalledTimes(said));
  },
);

test.each(["writing", "library", "stopped beside Chat"] as const)(
  "A New Design has the appropriate canvas and notice in %s",
  async (where) => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    );
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(1000);
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(700);
    const at = (hash: string) => ({ file: "index.html", query: "", hash });
    const design = {
      screens: ["Gift card", "Delivery"].map((title) => ({
        id: title,
        title,
        width: 340,
        height: 648,
        destination: at(title),
        page: "",
        position: null,
      })),
      states: [],
      flows: [],
      pages: [],
      sections: [],
      notes: [],
      controls: [],
      omitted: [],
    };
    mockIPC((command) => {
      if (command === "design_new")
        return where !== "writing"
          ? stopped
          : { ...started, asked: true, attempt_id: "try-1" };
      if (command === "artifact_attempt")
        return {
          id: "try-1",
          artifact_id: null,
          title: "Gift cards",
          artifact_type: "design",
          number: 1,
          starting_version_id: null,
          state: where === "writing" ? "writing" : "unfinished",
          reason: where === "writing" ? null : "stopped",
          error: null,
          error_code: null,
          note: null,
          started_at: "2027-01-01T10:00:00Z",
          last_activity_at: "2027-01-01T10:00:05Z",
          planned: 2,
          done: 0,
          unit: null,
          version_id: null,
          agent: "Codex",
          chat_id: "chat-1",
          chat: null,
          missing: ["Gift card", "Delivery"],
          parts: [],
          files: [],
          design,
        };
      return command === "agents_list" ? [] : null;
    });
    const client = {
      openChat: async () => ({
        cursor: 0,
        chat: {
          id: "chat-1",
          activity: where === "writing" ? "working" : "idle",
          harness: { id: "codex", name: "Codex" },
        },
        items: [],
      }),
      subscribe: () => () => {},
    };
    render(
      <TestReads>
        <ChatClientContext value={client as unknown as ChatClient}>
          {where === "library" ? (
            <FromLibrary />
          ) : (
            <NewDesignStage
              chatId="chat-1"
              onTitle={() => {}}
              onSaved={() => {}}
              onDiscarded={() => {}}
            />
          )}
        </ChatClientContext>
      </TestReads>,
    );
    if (where === "library") {
      await screen.findByRole("button", { name: "Continue" });
      expect(screen.queryByText("v1 wasn’t finished")).toBeNull();
      expect(isInaccessible(screen.getByText("Stopped after 2 screens"))).toBe(
        false,
      );
      await waitFor(() =>
        expect(
          document
            .querySelector(".design-slash")
            ?.closest("header")
            ?.contains(screen.getByRole("heading", { name: "Gift cards" })),
        ).toBe(true),
      );
    } else if (where === "stopped beside Chat") {
      expect(isInaccessible(await screen.findByText("Unfinished"))).toBe(false);
      await waitFor(() => {
        const overview = document.querySelector(".design-viewer");
        expect(overview?.querySelectorAll("[data-screen]")).toHaveLength(2);
        expect(overview?.hasAttribute("data-here")).toBe(false);
      });
    } else {
      await waitFor(() =>
        expect(
          screen.getAllByRole("img", {
            name: "Codex is working on this screen",
          }),
        ).toHaveLength(1),
      );
    }
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  },
);

function FromLibrary() {
  const detail = useRead(artifactAttemptRead, "try-1");
  return (
    <NewAttemptViewer
      detail={detail}
      narrow={false}
      onBack={() => {}}
      actions={{
        onOpenCurrent: () => {},
        onKeep: () => {},
        onSaved: () => {},
        onDiscarded: () => {},
        onOpenChat: () => {},
      }}
    />
  );
}
