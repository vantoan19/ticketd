// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { createMockChatClient } from "@/features/chats/mock-client";
import { AgentUsageSummary, UsageProblemCard } from "./AgentUsageSummary";
import type { HarnessUsage, UsageReading } from "./agent-usage";

afterEach(cleanup);

const whenRead = 1_800_000_000;
const reported: HarnessUsage = {
  state: "reported",
  identity: "system-account",
  account: null,
  plan: null,
  read_at: whenRead,
  windows: [
    { label: "Weekly", scope: "account", used_percent: 25, resets_at: null },
    {
      label: "Special",
      scope: { model: "special-v1" },
      used_percent: 100,
      resets_at: whenRead + 240,
    },
    { label: "General", used_percent: 99, resets_at: null },
  ],
};
const reading: UsageReading = {
  binding: null,
  phase: "done",
  answer: reported,
  observation: reported,
};

async function readyAgent() {
  const [agent] = await createMockChatClient({
    harnesses: [
      { id: "codex", name: "Codex", status: "ready", supports_usage: true },
    ],
  }).harnesses();
  if (!agent) throw new Error("Missing fixture agent");
  return agent;
}

test("shows the tightest applicable window and expires it at its reset", async () => {
  const agent = await readyAgent();
  const { rerender } = render(
    <AgentUsageSummary
      agent={agent}
      reading={reading}
      model="other-v1"
      now={whenRead * 1000}
    />,
  );
  expect(screen.getByText(/Weekly · 25% used · 75% remaining/)).toBeTruthy();
  expect(screen.getByText(/^Read just now/)).toBeTruthy();
  expect(
    screen.getByText(/Weekly/).closest("[data-slot=status-label]"),
  ).toBeNull();
  expect(screen.queryByText(/reported limit reached/i)).toBeNull();

  rerender(
    <AgentUsageSummary
      agent={agent}
      reading={reading}
      model="special-v1"
      now={(whenRead + 239) * 1000}
    />,
  );
  expect(
    screen.getByText(/Special \(special-v1\) · 100% used · 0% remaining/),
  ).toBeTruthy();
  expect(screen.getByText(/last read/i)).toBeTruthy();
  expect(
    screen.getByText(/Special/).closest("[data-slot=status-label]"),
  ).toBeTruthy();

  rerender(
    <AgentUsageSummary
      agent={agent}
      reading={reading}
      model="special-v1"
      now={(whenRead + 240) * 1000}
    />,
  );
  expect(screen.queryByText(/reported limit reached/i)).toBeNull();
  expect(screen.getByText(/Weekly · 25% used/)).toBeTruthy();

  rerender(
    <AgentUsageSummary
      agent={agent}
      reading={reading}
      model="special-v1"
      now={(whenRead + 900) * 1000}
    />,
  );
  expect(screen.getByText("No current usage reading")).toBeTruthy();
});

test("labels an exhausted model and keeps stale details available to the picker", async () => {
  const { container } = render(
    <AgentUsageSummary
      agent={await readyAgent()}
      reading={reading}
      model="special-v1"
      now={(whenRead + 185) * 1000}
      meter="picker"
    />,
  );
  expect(
    screen.getByText("0% left · Model").closest("[data-slot=status-label]"),
  ).toBeTruthy();
  expect(container.textContent).toContain("Stale");
  expect(screen.getByText(/^Resets /)).toBeTruthy();
  expect(
    screen.getByText(
      /Special \(special-v1\) · 100% used · Last read 3 min ago · Resets/,
    ),
  ).toBeTruthy();
});

test("does not treat an unscoped exhausted window as a saved Chat problem", async () => {
  const agent = await readyAgent();
  const usage = {
    ...reported,
    windows: [
      { label: "Matching display name", used_percent: 100, resets_at: null },
    ],
  };
  const unscoped = { ...reading, answer: usage, observation: usage };
  const { container, rerender } = render(
    <AgentUsageSummary
      agent={agent}
      reading={unscoped}
      model="matching-display-name"
      now={whenRead * 1000}
      problemsOnly
    />,
  );
  expect(container.textContent).toBe("");
  const online = vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
  fireEvent(window, new Event("offline"));
  try {
    expect(container.textContent).toBe("Offline");
  } finally {
    online.mockRestore();
    fireEvent(window, new Event("online"));
  }
  rerender(
    <AgentUsageSummary
      agent={agent}
      reading={unscoped}
      model="matching-display-name"
      now={whenRead * 1000}
    />,
  );
  expect(
    screen.getByText(/matching display name \(scope unknown\)/i),
  ).toBeTruthy();
});

test("measures remaining capacity and keeps the full reading accessible in the picker", async () => {
  render(
    <AgentUsageSummary
      agent={await readyAgent()}
      reading={reading}
      model="other-v1"
      now={whenRead * 1000}
      meter="picker"
    />,
  );
  expect(
    screen
      .getByRole("progressbar", { name: "Remaining" })
      .getAttribute("aria-valuenow"),
  ).toBe("75");
  expect(screen.getByText("75%")).toBeTruthy();
  expect(screen.getByText(/Weekly · 25% used/)).toBeTruthy();
});

test("a model-specific limit is labelled separately from account capacity", async () => {
  const scoped = {
    ...reported,
    windows: [
      {
        label: "5 hours",
        scope: { model: "special-v1" },
        used_percent: 88,
        resets_at: whenRead + 240,
      },
    ],
  };
  render(
    <AgentUsageSummary
      agent={await readyAgent()}
      reading={{ ...reading, answer: scoped, observation: scoped }}
      now={whenRead * 1000}
      meter="settings"
    />,
  );
  expect(screen.getByText("12% left · Model")).toBeTruthy();
  expect(screen.queryByRole("progressbar")).toBeNull();
});

test("keeps stale capacity labelled after a failed refresh", async () => {
  render(
    <AgentUsageSummary
      agent={await readyAgent()}
      reading={{ ...reading, answer: null }}
      model="other-v1"
      now={(whenRead + 200) * 1000}
      meter="picker"
    />,
  );
  expect(screen.getByText("Stale · Refresh failed")).toBeTruthy();
  expect(screen.getByText("75% left")).toBeTruthy();
  expect(screen.queryByRole("progressbar")).toBeNull();
});

test("UsageProblemCard renders a reached limit in the unified waiting card", async () => {
  const reached = {
    ...reported,
    windows: [
      {
        label: "Weekly",
        scope: "account" as const,
        used_percent: 100,
        resets_at: whenRead + 3600,
      },
    ],
  };
  const { container } = render(
    <UsageProblemCard
      agent={await readyAgent()}
      reading={{ ...reading, answer: reached, observation: reached }}
      model="other-v1"
      now={whenRead * 1000}
    />,
  );
  const card = container.querySelector<HTMLElement>('[data-wait-card="usage"]');
  expect(card).not.toBeNull();
  expect(
    card?.querySelector('[data-slot="status-dot"][data-tone="attention"]'),
  ).not.toBeNull();
  expect(card?.textContent).toContain("Reported limit reached");
  expect(card?.querySelector(".chat-request-age")?.textContent).toContain(
    "Resets",
  );
});
