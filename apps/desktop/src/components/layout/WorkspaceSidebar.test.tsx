// @vitest-environment jsdom
import { afterEach, expect, test, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { WorkspaceSidebar } from "@/components/layout/WorkspaceSidebar";
import { SidebarProvider } from "@/components/ui/sidebar";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  ChatFeatureContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";
import { InboxAttentionContext } from "@/features/tickets/use-inbox-attention";
import type { Attention } from "@/features/tickets/use-inbox-attention";

const setRead = vi.hoisted(() => vi.fn(async () => {}));
vi.mock("@/lib/api/inbox", () => ({ inboxClient: { setRead } }));
vi.mock("@/lib/api/plans", () => ({
  plansClient: { show: vi.fn(async () => ({ counts: null })) },
}));

// It is drawn whenever the sidebar itself is, so it counts those draws.
const drawn = vi.hoisted(() => vi.fn(() => null));
vi.mock("@/features/sync-status/SidebarSyncStatus", () => ({
  SidebarSyncStatus: drawn,
}));
vi.mock("@/components/layout/SidebarSettingsButton", () => ({
  SidebarSettingsButton: () => null,
}));

afterEach(cleanup);

function mount(over: {
  setView?: (view: string) => void;
  setCreating?: (value: boolean) => void;
  requestChat?: (request: unknown) => void;
  unread?: number;
  reload?: () => void;
}) {
  const attention = {
    entries: Array.from({ length: over.unread ?? 0 }, (_, id) => ({
      id: id + 1,
      read: false,
    })),
    needsCount: 0,
    reload: over.reload ?? vi.fn(),
  } as unknown as Attention;
  const feature = {
    overview: NO_CHAT_OVERVIEW,
    requestChat: over.requestChat ?? vi.fn(),
  };
  const setView = (over.setView ?? vi.fn()) as never;
  const setCreating = over.setCreating ?? vi.fn();
  const onOpenPalette = vi.fn();
  const scope = vi.fn();
  const onError = vi.fn();
  const onProjectChange = async () => {};
  const createTriggerRef = { current: null };
  const navigation = {
    kind: "all" as const,
    project: "all",
    plan: "",
  };
  const projects: [] = [];
  const plans: [] = [];
  const renderUi = () => (
    <StatusLineRegion>
      <SidebarProvider>
        <ChatFeatureContext value={feature as never}>
          <InboxAttentionContext value={attention}>
            <WorkspaceSidebar
              view="tickets"
              onOpenPalette={onOpenPalette}
              createDisabledReason={null}
              counts={null}
              hasTickets
              setView={setView}
              projects={projects}
              plans={plans}
              scope={scope}
              setCreating={setCreating}
              createTriggerRef={createTriggerRef}
              navigation={navigation}
              onError={onError}
              onProjectChange={onProjectChange}
            />
          </InboxAttentionContext>
        </ChatFeatureContext>
      </SidebarProvider>
    </StatusLineRegion>
  );
  return { ...render(renderUi()), renderUi };
}

test("All tickets offers Open and New ticket", () => {
  const setCreating = vi.fn();
  mount({ setCreating });
  fireEvent.contextMenu(screen.getByRole("button", { name: /All tickets/ }));
  expect(
    screen.getByRole("menu", { name: "All tickets actions" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("menuitem", { name: "New ticket" }));
  expect(setCreating).toHaveBeenCalledWith(true);
});

test("Chats offers New Chat and Inbox marks everything read with Undo", async () => {
  const requestChat = vi.fn();
  mount({ requestChat, unread: 2 });
  fireEvent.contextMenu(screen.getByRole("button", { name: /^Chats/ }));
  fireEvent.click(screen.getByRole("menuitem", { name: "New Chat" }));
  expect(requestChat).toHaveBeenCalledWith({ kind: "new" });
  fireEvent.contextMenu(screen.getByRole("button", { name: /^Inbox/ }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Mark all as read" }));
  await waitFor(() => expect(setRead).toHaveBeenCalled());
  expect((setRead.mock.calls[0] as unknown[])[0]).toEqual([1, 2]);
  expect((setRead.mock.calls[0] as unknown[])[1]).toBe(true);
});

test("Inbox's Mark all as read is unavailable with nothing unread", () => {
  mount({ unread: 0 });
  fireEvent.contextMenu(screen.getByRole("button", { name: /^Inbox/ }));
  expect(
    screen
      .getByRole("menuitem", { name: /Mark all as read/ })
      .getAttribute("aria-disabled"),
  ).toBe("true");
});

test("renders the Desktop 70 wordmark, search jump hint, and section hierarchy", () => {
  const { container } = mount({});
  const wordmark = container.querySelector(".sidebar-wordmark");
  expect(wordmark?.textContent).toBe("ticketd_");
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "New ticket" })).toBeTruthy();
  const jump = screen.getByRole("button", { name: "Search or jump to…" });
  expect(jump.querySelector(".ui-button-key-hint")?.textContent).toBeTruthy();
  expect(screen.getByRole("button", { name: "Projects" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Plans" })).toBeTruthy();
  expect(screen.getByText("Context").className).toContain("sidebar-heading");
});

test("stays still when its parent re-renders with unchanged props", () => {
  const { rerender, renderUi } = mount({});
  expect(drawn).toHaveBeenCalled();
  drawn.mockClear();
  rerender(renderUi());
  expect(drawn).not.toHaveBeenCalled();
});
