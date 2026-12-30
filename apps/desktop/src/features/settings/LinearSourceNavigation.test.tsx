// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { SettingsView } from "@/features/settings/SettingsView";
import type { SettingsPageId } from "@/features/settings/settings-sections";
import { SourceActivityContext } from "@/features/tickets/source-activity";
import type { SourceEntry } from "@/lib/api/sources";
import { TestReads } from "@/lib/workspace-reads/testing";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
afterEach(cleanup);

const source = {
  provider: "linear",
  name: "Linear",
  contract_version: 2,
  capabilities: ["discover", "fetch"],
  schema: { fields: [] },
};

function savedLinear(id: string, name: string): SourceEntry {
  return {
    source,
    saved: {
      id,
      provider: "linear",
      name,
      account: "Sample person",
      config: {},
      saved_at: "2026-12-29T08:00:00Z",
    },
  };
}

test.each([
  [
    [savedLinear("linear-engineering", "Engineering source")],
    "Engineering source",
  ],
  [
    [
      savedLinear("linear-engineering", "Engineering source"),
      savedLinear("linear-design", "Design source"),
    ],
    "Ticket sources",
  ],
] satisfies [SourceEntry[], string][])(
  "the Linear connector links back to %s as %s",
  async (entries, destination) => {
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "list_plugin_connectors") {
        return [
          {
            id: "linear",
            name: "Linear",
            description: "Find, read and write issues",
            host: "mcp.linear.app",
            opens: "Issues in available teams",
            reads: "Read issues",
            asks: "Create issues",
            sign_in: "browser_or_api_key",
            uses_browser: false,
            status: "disconnected",
            account: null,
          },
        ];
      }
      return [];
    });
    function Settings() {
      const [selected, setSelected] = useState<SettingsPageId>(
        "source-linear-engineering",
      );
      return (
        <SourceActivityContext.Provider
          value={{
            entries,
            github: null,
            refreshing: false,
            sources: [],
            intervalSecs: null,
            openSettings: () => {},
            refreshAll: async () => {},
          }}
        >
          <SettingsView
            selected={selected}
            onSelect={setSelected}
            onRestore={async () => {}}
          />
        </SourceActivityContext.Provider>
      );
    }
    const user = userEvent.setup();
    render(<Settings />, { wrapper: TestReads });

    await user.click(await screen.findByRole("button", { name: "Plugins" }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "Linear" }),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: /Ticket sources$/ }));
    expect(
      await screen.findByRole("heading", { level: 1, name: destination }),
    ).toBeTruthy();
  },
);
