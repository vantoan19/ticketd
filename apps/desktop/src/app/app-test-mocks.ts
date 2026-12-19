import { createElement } from "react";
import { vi } from "vitest";
import { compactFixture } from "@/test/ticket-row-fixtures";
import type { Ticket } from "@/lib/api/client";

// Pure mock definitions with zero imports from App or any mocked module so `vi.mock` factories
// can dynamically import this file without circular evaluation.

export const viewportState = {
  narrowViewport: false,
  ticketListWidth: null as number | null,
  /** The Tickets workspace's width, for a test that needs one between the two breakpoints. */
  workspaceWidth: null as number | null,
  tokenCalls: 0,
};

export const viewportListeners = new Set<() => void>();

export const graphAvailability = { workspaceGraphEnabled: false };

export const bridge = {
  invoke: vi.fn(),
  // Moves on every poll, so each tick looks like a change made elsewhere.
  token: { next: (): number => ++viewportState.tokenCalls },
};

export const tauriCoreMock = {
  invoke: async (command: string, args: unknown) => {
    if (command === "find_ticket_rows") {
      const tickets: Ticket[] = await bridge.invoke("find_tickets", args);
      return tickets.map((ticket) => compactFixture(ticket));
    }
    if (command === "find_tickets_with_updates") {
      const tickets: unknown[] = await bridge.invoke("find_tickets", args);
      if (args && typeof args === "object" && "projection" in args) {
        const projection = args as {
          ids?: string[];
          references?: string[];
        };
        const metadata = (tickets as Ticket[]).filter(
          (ticket) =>
            (!projection.ids || projection.ids.includes(ticket.id)) &&
            (!projection.references ||
              projection.references.includes(ticket.reference)),
        );
        return { items: metadata, omitted: false };
      }
      return tickets.map((ticket) => ({
        ticket,
        latest_update:
          (ticket as { progress_summary?: unknown }).progress_summary ?? null,
      }));
    }
    if (command === "workspace_change_token") return bridge.token.next();
    return bridge.invoke(command, args);
  },
};

// The desktop sends the sync status when it changes; a test sends it here.
export const syncPush = {
  send: (status: unknown): void => void status,
};

export async function onSyncStatusMock(handler: (status: never) => void) {
  syncPush.send = (status) => handler(status as never);
  return () => {};
}

export const launchMock = { launch: vi.fn() };

export const codeMirrorMock = {
  default: ({
    value,
    onChange,
    readOnly,
    "aria-label": label,
  }: {
    value: string;
    onChange: (value: string) => void;
    readOnly: boolean;
    "aria-label": string;
  }) =>
    createElement("textarea", {
      "aria-label": label,
      readOnly,
      value,
      onChange: (event: { target: { value: string } }) =>
        onChange(event.target.value),
    }),
};
