// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { createMockChatClient } from "@/features/chats/mock-client";
import { AgentUsageSummary } from "./AgentUsageSummary";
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
