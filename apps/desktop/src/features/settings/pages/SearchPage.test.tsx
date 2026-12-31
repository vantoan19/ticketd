// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { SearchPage } from "@/features/settings/pages/SearchPage";
import { SettingsStateContext } from "@/features/settings/use-settings-state";
import {
  SEARCH_INPUT_ID,
  type SettingsPageId,
} from "@/features/settings/settings-sections";
import { SyncStatusContext } from "@/features/sync/sync-status";
import { notConnected, syncStatus } from "@/features/sync/sync-fixtures";
import type { SyncStatus } from "@/lib/sync-api";
import type { SourceEntry } from "@/lib/api/sources";
import { githubSource } from "@/test/source-fixtures";

vi.mock("@/features/settings/sources/use-sources", () => ({
  useSources: () => ({ entries: sourceList, loading: false }),
}));

let sourceList: SourceEntry[] = [];

afterEach(() => {
  cleanup();
  sourceList = [];
  vi.restoreAllMocks();
});

function onPlatform(platform: string) {
  vi.spyOn(navigator, "platform", "get").mockReturnValue(platform);
}

/** The page as the app mounts it: the query is typed in the nav's field, so the test brings one. */
function Harness({
  openSetting,
  query = "",
  fieldKey = "one",
  browserSupported,
  sync = null,
}: {
  openSetting: (page: SettingsPageId, title: string) => void;
  query?: string;
  /** A new key replaces the field with a new element, as a narrow window moves it into the sheet. */
  fieldKey?: string;
  browserSupported?: boolean;
  sync?: SyncStatus | null;
}) {
  return (
    <SyncStatusContext.Provider
      value={{
        status: sync,
        apply: () => {},
        refresh: () => Promise.reject(new Error("unused")),
        openSettings: () => {},
        openReview: () => {},
      }}
    >
      <SettingsStateContext.Provider
        value={{
          query,
          setQuery: () => {},
          openPage: () => {},
          openSetting,
          needsSetup: {},
          refreshIndicators: () => {},
          ...(browserSupported !== undefined && { browserSupported }),
        }}
      >
        <input
          key={fieldKey}
          id={SEARCH_INPUT_ID}
          type="search"
          aria-label="Search settings"
        />
        <SearchPage />
      </SettingsStateContext.Provider>
    </SyncStatusContext.Provider>
  );
}

const field = () => screen.getByRole("searchbox", { name: "Search settings" });
const results = () => screen.getAllByRole("link");
const titles = () =>
  results().map(
    (link) => link.querySelector(".settings-list-row-title")?.textContent,
  );
const selected = () =>
  results().filter((link) => link.getAttribute("aria-current") === "true");

test("an empty query asks for a word and lists nothing", () => {
  render(<Harness openSetting={() => {}} />);
  expect(screen.getByRole("status").textContent).toBe(
    "Type to search every setting by name, description or related word.",
  );
  expect(screen.queryByRole("link")).toBeNull();
  // The one field is in the nav; the page has none of its own.
  expect(screen.getAllByRole("searchbox")).toHaveLength(1);
});

test("results are one flat list under a count, with the page of each as Group › Page", () => {
  render(<Harness openSetting={() => {}} query="report" />);
  expect(screen.getByRole("heading", { level: 2 }).textContent).toMatch(
    /^\d+ settings match “report”$/,
  );
  expect(screen.getByText("Enter opens the first one.")).toBeTruthy();
  const star = results().find((link) =>
    link.textContent?.includes("Report an issue"),
  );
  expect(
    star?.querySelector(".settings-list-row-description")?.textContent,
  ).toBe("Help › About");
  // The page's icon, then the name, the page and a chevron.
  expect(star?.querySelectorAll("svg")).toHaveLength(2);
  // No box per page, and no description of the setting.
  expect(screen.queryAllByRole("region")).toHaveLength(1);
});

test("one match reads in the singular", () => {
  render(<Harness openSetting={() => {}} query="onboarding" />);
  expect(screen.getByRole("heading", { level: 2 }).textContent).toBe(
    "1 setting matches “onboarding”",
  );
});

test("files and attachments rank Storage before rows that only mention them", () => {
  const storage = "Workspace › Storage";
  for (const query of ["files", "attachments"]) {
    const { unmount } = render(
      <Harness openSetting={() => {}} query={query} />,
    );
    const where = results().map(
      (link) =>
        link.querySelector(".settings-list-row-description")?.textContent,
    );
    expect(where[0], query).toBe(storage);
    const lastStorage = where.lastIndexOf(storage);
    expect(where.slice(0, lastStorage + 1), query).toEqual(
      Array(lastStorage + 1).fill(storage),
    );
    unmount();
  }
});

test("the first result is selected, and the match is marked in its title", () => {
  render(<Harness openSetting={() => {}} query="theme" />);
  expect(selected()).toEqual([results()[0]]);
  expect(results()[0]?.querySelector("mark")?.textContent).toBe("Theme");
});

test("Enter in the field opens the first result", () => {
  const openSetting = vi.fn();
  render(<Harness openSetting={openSetting} query="theme" />);
  fireEvent.keyDown(field(), { key: "Enter" });
  expect(openSetting).toHaveBeenCalledTimes(1);
  expect(openSetting).toHaveBeenCalledWith("appearance", "Theme");
});

test("the arrows move the selection and stop at both ends; Enter opens the selected result", () => {
  const openSetting = vi.fn();
  render(<Harness openSetting={openSetting} query="backup" />);
  const count = results().length;
  expect(count).toBeGreaterThan(2);
  fireEvent.keyDown(field(), { key: "ArrowUp" });
  expect(selected()).toEqual([results()[0]]);
  fireEvent.keyDown(field(), { key: "ArrowDown" });
  fireEvent.keyDown(field(), { key: "ArrowDown" });
  expect(selected()).toEqual([results()[2]]);
  expect(field().getAttribute("aria-activedescendant")).toBe(results()[2]?.id);
  fireEvent.keyDown(field(), { key: "Enter" });
  expect(openSetting).toHaveBeenCalledWith(
    "backups-export",
    titles()[2] as string,
  );
  for (let press = 0; press < count; press += 1)
    fireEvent.keyDown(field(), { key: "ArrowDown" });
  expect(selected()).toEqual([results()[count - 1]]);
  fireEvent.keyDown(field(), { key: "ArrowUp" });
  expect(selected()).toEqual([results()[count - 2]]);
});

test("a new query selects the first result again", () => {
  const { rerender } = render(
    <Harness openSetting={() => {}} query="backup" />,
  );
  fireEvent.keyDown(field(), { key: "ArrowDown" });
  expect(selected()).toEqual([results()[1]]);
  rerender(<Harness openSetting={() => {}} query="backups" />);
  expect(selected()).toEqual([results()[0]]);
});

test("while the page fades out after the field is cleared, the last results stay", () => {
  const { rerender } = render(
    <Harness openSetting={() => {}} query="backup" />,
  );
  const before = titles();
  rerender(<Harness openSetting={() => {}} query="" />);
  expect(titles()).toEqual(before);
  expect(
    screen.queryByText(
      "Type to search every setting by name, description or related word.",
    ),
  ).toBeNull();
});

test("choosing a result opens its page and names the setting to show", () => {
  const openSetting = vi.fn();
  render(<Harness openSetting={openSetting} query="backup" />);
  fireEvent.click(screen.getByRole("link", { name: /Restore points/ }));
  expect(openSetting).toHaveBeenCalledWith("backups-export", "Restore points");
});

test("a query with no match says so, offers other words and no shortcuts", () => {
  sourceList = [githubSource];
  const openSetting = vi.fn();
  render(<Harness openSetting={openSetting} query="proxy" />);
  expect(screen.getByText("No settings match “proxy”")).toBeTruthy();
  expect(
    screen.getByText("Try another word, such as theme, sync or backup."),
  ).toBeTruthy();
  expect(screen.queryByRole("button")).toBeNull();
  expect(screen.queryByRole("link")).toBeNull();
  expect(screen.queryByRole("heading", { level: 2 })).toBeNull();
  // Enter has nothing to open.
  fireEvent.keyDown(field(), { key: "Enter" });
  expect(openSetting).not.toHaveBeenCalled();
});

test("GitHub has one result on Ticket sources and its repositories have their own result", () => {
  sourceList = [githubSource];
  const openSetting = vi.fn();
  render(<Harness openSetting={openSetting} query="github" />);
  const first = results()[0] as HTMLElement;
  expect(within(first).getByText("GitHub", { selector: "mark" })).toBeTruthy();
  expect(first.textContent).toContain("Connections › Ticket sources");
  fireEvent.click(first);
  expect(openSetting).toHaveBeenLastCalledWith("ticket-sources", "GitHub");
  fireEvent.click(screen.getByRole("link", { name: /^Repositories/ }));
  expect(openSetting).toHaveBeenLastCalledWith("source-github", "Repositories");
});

test("arrows and Enter still drive the results after the nav replaces the search field", () => {
  const openSetting = vi.fn();
  const { rerender } = render(
    <Harness openSetting={openSetting} query="report" />,
  );
  rerender(
    <Harness openSetting={openSetting} query="report" fieldKey="sheet" />,
  );
  fireEvent.keyDown(field(), { key: "ArrowDown" });
  expect(selected()).toEqual([results()[1]]);
  fireEvent.keyDown(field(), { key: "Enter" });
  expect(openSetting).toHaveBeenCalledTimes(1);
  expect(openSetting.mock.calls[0]?.[1]).toBe(titles()[1]);
  // The new field names the selected result for screen readers.
  expect(field().getAttribute("aria-activedescendant")).toBe(results()[1]?.id);
});

test("a selection past the end of a shortened result list falls back to the last result", () => {
  const second: SourceEntry = {
    ...githubSource,
    source: { ...githubSource.source, provider: "work-issues" },
    saved: {
      id: "work-issues",
      name: "GitHub work",
      provider: "work-issues",
      config: {},
      account: "octo",
      saved_at: "2026-01-01T00:00:00Z",
    },
  };
  sourceList = [githubSource, second];
  const openSetting = vi.fn();
  const { rerender } = render(
    <Harness openSetting={openSetting} query="github" />,
  );
  const many = results().length;
  for (let step = 0; step < many; step += 1)
    fireEvent.keyDown(field(), { key: "ArrowDown" });
  expect(selected()).toEqual([results()[many - 1]]);
  // A connection goes away while the same words are typed.
  sourceList = [githubSource];
  rerender(<Harness openSetting={openSetting} query="github" />);
  expect(results().length).toBeLessThan(many);
  expect(selected()).toEqual([results()[results().length - 1]]);
  fireEvent.keyDown(field(), { key: "Enter" });
  expect(openSetting).toHaveBeenCalledTimes(1);
  expect(field().getAttribute("aria-activedescendant")).toBe(
    results()[results().length - 1]?.id,
  );
});

test("search keeps a saved connection and a colliding unsaved provider on separate pages", () => {
  const desk: SourceEntry = {
    ...githubSource,
    source: {
      ...githubSource.source,
      provider: "desk",
      name: "Desk",
      schema: {
        fields: [
          { key: "board", label: "Board", required: true, type: "text" },
        ],
      },
    },
    saved: {
      id: "desk-2",
      name: "Desk Studio",
      provider: "desk",
      config: { board: "Existing" },
      account: "studio",
      saved_at: "2026-01-01T00:00:00Z",
    },
  };
  const deskNext: SourceEntry = {
    ...desk,
    source: { ...desk.source, provider: "desk-2", name: "Desk Next" },
    saved: null,
  };
  sourceList = [desk, deskNext];
  const openSetting = vi.fn();
  render(<Harness openSetting={openSetting} query="desk" />);
  const links = results().map((el) => ({
    text: el.textContent ?? "",
    href: el.getAttribute("href"),
  }));
  const studio = links.find((item) => item.text.includes("Desk Studio"));
  const next = links.find((item) => item.text.includes("Desk Next"));
  expect(studio).toBeTruthy();
  expect(next).toBeTruthy();
  const studioDiscovery = links.find(
    (item) =>
      item.text.includes("Discovery") &&
      item.text.includes("Connections › Desk Studio"),
  );
  const nextDiscovery = links.find(
    (item) =>
      item.text.includes("Discovery") &&
      item.text.includes("Connections › Desk Next"),
  );
  expect(studioDiscovery?.href).toBe("#settings-source-desk-2");
  expect(nextDiscovery?.href).not.toBe("#settings-source-desk-2");
});

test("Windows omits macOS-only Screen Recording permission while macOS includes it", () => {
  onPlatform("Win32");
  const openSetting = vi.fn();
  const { unmount } = render(
    <Harness openSetting={openSetting} query="screen recording" />,
  );
  expect(screen.queryByRole("link")).toBeNull();
  expect(screen.getByText("No settings match “screen recording”")).toBeTruthy();
  unmount();

  onPlatform("MacIntel");
  render(<Harness openSetting={openSetting} query="screen recording" />);
  const link = screen.getByRole("link", {
    name: /Screen Recording permission/,
  });
  fireEvent.click(link);
  expect(openSetting).toHaveBeenCalledWith(
    "quick-capture",
    "Screen Recording permission",
  );
});

test("Linux omits Browser settings when browserSupported is false as well as Screen Recording permission", () => {
  onPlatform("Linux x86_64");
  const { rerender } = render(
    <Harness
      openSetting={() => {}}
      query="browsing"
      browserSupported={false}
    />,
  );
  expect(screen.queryByRole("link")).toBeNull();

  rerender(
    <Harness
      openSetting={() => {}}
      query="open links"
      browserSupported={false}
    />,
  );
  expect(screen.queryByRole("link")).toBeNull();

  rerender(
    <Harness
      openSetting={() => {}}
      query="screen recording"
      browserSupported={false}
    />,
  );
  expect(screen.queryByRole("link")).toBeNull();

  rerender(
    <Harness openSetting={() => {}} query="open links" browserSupported />,
  );
  expect(screen.getByRole("link", { name: /^Open links/ })).toBeTruthy();
});

test("unavailable connected-only Workspace sync actions are omitted when sync is not connected", () => {
  const unavailableStates: [string, SyncStatus | null][] = [
    ["loading", null],
    ["not connected", notConnected()],
    [
      "choosing",
      syncStatus({
        connection: "choosing",
        folder: null,
        state: "saved_locally",
        last_synced_at: null,
      }),
    ],
    [
      "first sync in progress",
      syncStatus({
        first_sync: { direction: "upload", done: 1, total: 5 },
        recovery: null,
      }),
    ],
  ];

  for (const [label, status] of unavailableStates) {
    const { unmount } = render(
      <Harness openSetting={() => {}} query="sync" sync={status} />,
    );
    expect(titles(), label).toContain("Workspace sync");
    expect(titles(), label).not.toContain("Computers");
    expect(titles(), label).not.toContain("Check for changes every");
    expect(titles(), label).not.toContain("Files from your other computers");
    expect(titles(), label).not.toContain("Stop syncing on this computer");
    unmount();

    const stopView = render(
      <Harness openSetting={() => {}} query="disconnect" sync={status} />,
    );
    expect(
      screen.queryByRole("link", { name: /^Stop syncing on this computer/ }),
      `${label}: disconnect`,
    ).toBeNull();
    stopView.unmount();
  }
});

test("connected Workspace sync offers Computers, Stop syncing, and sync options for Drive, S3, and recovery", () => {
  const connectedStates: [string, SyncStatus][] = [
    ["Google Drive", syncStatus()],
    [
      "Amazon S3",
      syncStatus({
        provider: "s3",
        account: "arn:aws:iam::123:user/me",
        s3: {
          bucket: "team-bucket",
          prefix: "ticketd/",
          profile: "work",
          aws_cli_path: null,
        },
      }),
    ],
    [
      "recovery during first sync",
      syncStatus({
        first_sync: { direction: "upload", done: 1, total: 5 },
        recovery: "offline",
      }),
    ],
  ];

  for (const [label, status] of connectedStates) {
    const openSetting = vi.fn();
    const { rerender, unmount } = render(
      <Harness openSetting={openSetting} query="computers" sync={status} />,
    );
    const computersLink = screen.getByRole("link", { name: /^Computers/ });
    fireEvent.click(computersLink);
    expect(openSetting, label).toHaveBeenLastCalledWith(
      "workspace-sync",
      "Computers",
    );

    rerender(
      <Harness openSetting={openSetting} query="stop syncing" sync={status} />,
    );
    const stopLink = screen.getByRole("link", {
      name: /^Stop syncing on this computer/,
    });
    fireEvent.click(stopLink);
    expect(openSetting, label).toHaveBeenLastCalledWith(
      "workspace-sync",
      "Stop syncing on this computer",
    );

    rerender(
      <Harness
        openSetting={openSetting}
        query="check for changes"
        sync={status}
      />,
    );
    expect(
      screen.getByRole("link", { name: /^Check for changes every/ }),
      label,
    ).toBeTruthy();

    rerender(
      <Harness
        openSetting={openSetting}
        query="files from your other computers"
        sync={status}
      />,
    );
    expect(
      screen.getByRole("link", { name: /^Files from your other computers/ }),
      label,
    ).toBeTruthy();

    unmount();
  }
});
