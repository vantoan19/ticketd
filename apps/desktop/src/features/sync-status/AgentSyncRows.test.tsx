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
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RestorePointsProvider } from "@/features/backups/RestorePointsProvider";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { agentSkillsClient } from "@/lib/api/agent-skills";
import { workspaceClient } from "@/lib/api/workspace";
import { SettingsStateContext } from "@/features/settings/use-settings-state";
import { SidebarSyncStatus } from "./SidebarSyncStatus";
import { agentUsageClient, type HarnessUsage } from "./agent-usage";

vi.mock("@/lib/api/agent-skills", () => ({
  agentSkillsClient: { install: vi.fn() },
}));

const read = vi.spyOn(agentUsageClient, "read");
const openSettings = vi.fn();
const refreshIndicators = vi.fn();
const readUsage = (percent: number): HarnessUsage => ({
  state: "reported",
  plan: "Plus",
  account: "sam@example.com",
  read_at: Math.floor(Date.now() / 1000),
  windows: [
    { label: "Session", used_percent: 12, resets_at: null },
    {
      label: "Weekly",
      used_percent: percent,
      resets_at: Math.floor(Date.now() / 1000) + 3600,
    },
  ],
});

beforeEach(() => {
  read.mockReset();
  vi.spyOn(workspaceClient, "restorePoints").mockResolvedValue({
    points: [],
    total_bytes: 0,
  });
});
afterEach(() => {
  cleanup();
  vi.mocked(workspaceClient.restorePoints).mockRestore();
});

async function openPopup(
  skill: "installed" | "update_available" = "installed",
) {
  const client = createMockChatClient({
    harnesses: [
      { id: "claude-code", name: "Claude Code", status: "ready" },
      { id: "codex", name: "Codex", status: "ready" },
      { id: "antigravity", name: "Antigravity", status: "sign_in_unknown" },
    ],
  });
  render(
    <ChatClientContext value={client}>
      <SettingsNavigation value={openSettings}>
        <SettingsStateContext.Provider
          value={{
            query: "",
            setQuery: () => {},
            openPage: openSettings,
            needsSetup: {},
            refreshIndicators,
            agentSkills: [
              {
                id: "codex",
                name: "Codex",
                path: "",
                detected: true,
                state: skill,
                error: null,
              },
            ],
          }}
        >
          <SidebarSyncStatus />
        </SettingsStateContext.Provider>
      </SettingsNavigation>
    </ChatClientContext>,
    { wrapper: RestorePointsProvider },
  );
  fireEvent.click(screen.getByRole("button", { name: /Sync status/ }));
  return screen.findByRole("button", { name: "Codex" });
}

test.each([79, 80, 100])(
  "shows the tightest window with %i percent consumed",
  async (percent) => {
    read.mockResolvedValue(readUsage(percent));
    const row = await openPopup();
    if (percent === 100) {
      expect(await screen.findByText("Limit reached")).toBeTruthy();
    } else {
      expect(await screen.findByText(`${percent}% used`)).toBeTruthy();
      expect(!!row.querySelector("[data-tone=attention]")).toBe(percent >= 80);
    }
    fireEvent.click(row, { detail: 1 });
    const card = within(
      await screen.findByRole("region", { name: "Codex details" }),
    );
    expect(card.getByText("Plus")).toBeTruthy();
    expect(card.getByText("sam@example.com")).toBeTruthy();
    expect(
      card
        .getByRole("progressbar", { name: "Session" })
        .getAttribute("aria-valuenow"),
    ).toBe("12");
    expect(
      card
        .getByRole("progressbar", { name: "Weekly" })
        .getAttribute("aria-valuenow"),
    ).toBe(String(percent));
  },
);

test("ignores an expired limit and keeps windows without a reported reset", async () => {
  const usage = readUsage(79);
  usage.windows.unshift({
    label: "Expired window",
    used_percent: 100,
    resets_at: Math.floor(Date.now() / 1000) - 120,
  });
  read.mockResolvedValue(usage);
  const row = await openPopup();
  expect(await screen.findByText("79% used")).toBeTruthy();
  expect(screen.queryByText("Limit reached")).toBeNull();
  fireEvent.click(row, { detail: 1 });
  const card = within(
    await screen.findByRole("region", { name: "Codex details" }),
  );
  expect(card.getByRole("progressbar", { name: "Session" })).toBeTruthy();
  expect(
    card.queryByRole("progressbar", { name: "Expired window" }),
  ).toBeNull();
});

test("keeps the skill fix while usage is unavailable and skips refresh for Antigravity", async () => {
  read.mockRejectedValue(new Error("timeout"));
  vi.mocked(agentSkillsClient.install).mockResolvedValue({ backup: null });
  const row = await openPopup("update_available");
  fireEvent.click(row, { detail: 1 });
  const card = within(
    await screen.findByRole("region", { name: "Codex details" }),
  );
  expect(card.getByText("Older than this app")).toBeTruthy();
  await act(async () =>
    fireEvent.click(card.getByRole("button", { name: "Update skill" })),
  );
  expect(agentSkillsClient.install).toHaveBeenCalledWith("codex", false);
  const other = screen.getByRole("button", { name: "Antigravity" });
  fireEvent.click(other, { detail: 1 });
  expect(screen.getByText("Doesn’t report usage to ticketd")).toBeTruthy();
  expect(
    screen.queryByRole("button", {
      name: "Refresh Antigravity usage",
      hidden: true,
    }),
  ).toBeNull();
});

test("drops an in-flight reading when the window regains focus and checks the new account", async () => {
  let settleFirst!: (value: HarnessUsage) => void;
  read.mockReturnValueOnce(
    new Promise((resolve) => {
      settleFirst = resolve;
    }),
  );
  read.mockResolvedValueOnce({
    state: "signed_out",
    plan: null,
    account: null,
    read_at: null,
    windows: [],
  });
  const row = await openPopup();
  expect(await screen.findByText("Reading usage…")).toBeTruthy();
  await waitFor(() => expect(read).toHaveBeenCalledTimes(1));
  fireEvent.focus(window);
  expect(read).toHaveBeenCalledTimes(1);
  await act(async () => settleFirst(readUsage(100)));
  expect(await screen.findByText("Signed out")).toBeTruthy();
  expect(read).toHaveBeenCalledTimes(2);
  expect(screen.queryByText("Limit reached")).toBeNull();
  fireEvent.click(row, { detail: 1 });
  expect(screen.queryByText("sam@example.com")).toBeNull();
});
