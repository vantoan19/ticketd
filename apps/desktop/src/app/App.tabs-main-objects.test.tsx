// @vitest-environment jsdom
import { vi } from "vitest";

vi.mock(
  "@/lib/feature-availability",
  async () => (await import("./app-test-mocks")).graphAvailability,
);
vi.mock(
  "@tauri-apps/api/core",
  async () => (await import("./app-test-mocks")).tauriCoreMock,
);
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  onSyncStatus: (await import("./app-test-mocks")).onSyncStatusMock,
}));
vi.mock("@/features/tickets/DependencyGraph", () => ({ default: () => null }));
vi.mock(
  "@/components/layout/launch",
  async () => (await import("./app-test-mocks")).launchMock,
);
vi.mock(
  "@uiw/react-codemirror",
  async () => (await import("./app-test-mocks")).codeMirrorMock,
);

import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, test } from "vitest";
import { App } from "@/app/App";
import { bridgeDefault } from "@/test/bridge-defaults";
import {
  bridge,
  bulkTicket,
  counted,
  setupAppTestLifecycle,
} from "./app-test-harness";

setupAppTestLifecycle();

test("Empty Chats list and New Chat are not main objects and close an open Tabs panel without wiping saved tabs", async () => {
  await import("@/features/chats/ChatsView");
  const plan = {
    id: "P-chat-close",
    name: "Main object plan",
    archived: false,
  };
  const tickets = [
    bulkTicket(1, {
      title: "Plan member ticket",
      plan_id: plan.id,
      availability: "Ready",
    }),
  ];
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets")
        return Number(args.offset ?? 0) === 0 ? tickets : [];
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 1 }),
          members: tickets,
          documents: [],
        };
      if (command === "show_ticket") return tickets[0];
      if (command === "list_chats") return [];
      return bridgeDefault(command, args);
    },
  );

  render(<App />);

  // Open a Plan main object and open a ticket tab in its Tabs panel.
  fireEvent.click(
    await screen.findByRole("button", { name: /^Main object plan/ }),
  );
  fireEvent.click(screen.getByRole("radio", { name: "List" }));
  fireEvent.click(
    await screen.findByRole("button", { name: /Plan member ticket/ }),
  );
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();

  // Navigate to Chats when the list is empty (shows New Chat draft, NOT an open Chat).
  fireEvent.click(screen.getByRole("button", { name: /^Chats/ }));
  await waitFor(() => {
    expect(
      screen.queryByRole("button", { name: "Open T-KQ1 as main view" }),
    ).toBeNull();
  });

  // Returning to the Plan still has its saved tab (panel closed without wiping saved tabs).
  fireEvent.click(screen.getByRole("button", { name: /^Main object plan/ }));
  const tabsToggle = await screen.findByRole("button", { name: /Tabs/ });
  expect(tabsToggle.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(tabsToggle);
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();
});
