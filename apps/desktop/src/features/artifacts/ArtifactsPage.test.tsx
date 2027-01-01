// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import userEvent from "@testing-library/user-event";
import { ChatRequestsContext } from "@/features/chats/chat-contexts";
import type { ArtifactLibraryEntry } from "@/lib/api/artifacts";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ArtifactsPage } from "./ArtifactsPage";
import { freshArtifactsPlace } from "./artifacts-place";
import { artifactView } from "./organize/test-fixtures";

afterEach(() => {
  cleanup();
  clearMocks();
  vi.unstubAllGlobals();
});

const entry = (id: string): ArtifactLibraryEntry => ({
  id,
  title: `Title ${id}`,
  summary: null,
  artifact_type: "file",
  current_version_id: `${id}-1`,
  number: 1,
  changed_at: "2026-12-25T09:00:00Z",
  author: null,
  projects: [],
  plans: [],
  tickets: [],
  tags: [],
  favorite: false,
  archived: false,
  unresolved: false,
  incomplete: false,
  member_count: 1,
  primary: "file.txt",
  primary_filename: "notes.bin",
  thumbnail: null,
});

test("a newly saved Artifact leaves the one being read on screen", async () => {
  let entries = [entry("a")];
  mockIPC((command, args) => {
    if (command === "artifact_library")
      return { entries, total: entries.length };
    if (command === "artifact_library_filters")
      return {
        authors: [],
        by_person: true,
        tags: [],
        tickets: [],
        plans: [],
        projects: [],
      };
    if (command !== "artifact_open") return undefined;
    const { id } = args as { id: string };
    return { ...artifactView, id, title: `Title ${id}`, files: [], links: [] };
  });
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <ArtifactsPage
        places={{ recall: () => undefined, remember: () => {} }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );
  await screen.findByRole("region", { name: "Title a" });

  entries = [entry("b"), entry("a")];
  act(() => signal.change());
  await screen.findByRole("button", { name: /Title b/ });
  screen.getByRole("region", { name: "Title a" });
});

test("Retry on an incomplete version fetches its Files and says which did not come", async () => {
  const asked: unknown[] = [];
  const view = {
    ...artifactView,
    links: [],
    files: [
      {
        name: "cover.png",
        role: "primary",
        primary: true,
        file_id: "file-1",
        filename: "cover.png",
        size_bytes: 1,
        locator: "file-1/cover.png",
        target: null,
        missing: "not on this computer",
      },
    ],
  };
  mockIPC((command, args) => {
    if (command === "artifact_download") asked.push(args);
    if (command === "artifact_open" || command === "artifact_download")
      return view;
    if (command === "artifact_library") return { entries: [], total: 0 };
    return undefined;
  });
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ArtifactsPage
        places={{
          recall: <T,>() =>
            ({
              ...freshArtifactsPlace,
              open: { id: view.id, version: null },
              details: true,
            }) as T,
          remember: () => {},
        }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );
  const details = within(
    await screen.findByRole("complementary", { name: "Artifact details" }),
  );
  fireEvent.click(await details.findByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(asked).toEqual([{ id: view.id, versionId: view.version_id }]),
  );
  // Said in the details, which cover the page when it is one pane wide.
  await details.findByText(/Sync could not deliver cover\.png\./);
  fireEvent.click(details.getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(asked).toHaveLength(2));
});

const version = (number: number, current: boolean) => ({
  id: `version-${number}`,
  number,
  current,
  saved_at: "2026-12-18T10:00:00Z",
  saved_by: null,
  device: null,
  note: null,
  restored_from: null,
  approvals: [],
  removed: false,
  contender: false,
  shared_base: false,
  draft_base: null,
  passed_over: [],
});

const missingCover = {
  name: "cover.png",
  role: "primary",
  primary: true,
  file_id: "file-1",
  filename: "cover.png",
  size_bytes: 1,
  locator: "file-1/cover.png",
  target: null,
  missing: "its stored bytes are missing",
};

/** The page on one Artifact whose cover is not on this computer. */
function openMissing({
  setting,
  removed = false,
}: {
  setting: "automatic" | "on_open";
  removed?: boolean;
}) {
  const asked: unknown[] = [];
  const view = { ...artifactView, links: [], files: [missingCover] };
  mockIPC((command, args) => {
    if (command === "artifact_download") asked.push(args);
    if (command === "artifact_open" || command === "artifact_download")
      return view;
    if (command === "artifact_versions")
      return [{ ...version(1, true), removed }];
    if (command === "artifact_library") return { entries: [], total: 0 };
    if (command === "sync_settings")
      return {
        desktop_name: "Desk",
        device_code: "AA",
        poll_interval_secs: 60,
        attachment_download: setting,
      };
    return undefined;
  });
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ArtifactsPage
        places={{
          recall: <T,>() =>
            ({
              ...freshArtifactsPlace,
              open: { id: view.id, version: null },
            }) as T,
          remember: () => {},
        }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );
  return asked;
}

test("Download when opened gets a version's Files once, and then the viewer offers Retry", async () => {
  const asked = openMissing({ setting: "on_open" });
  await screen.findByText(/Sync could not deliver cover\.png\./);
  expect(asked).toEqual([
    { id: artifactView.id, versionId: artifactView.version_id },
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(asked).toHaveLength(2));
});

test("Download automatically leaves the Files to sync, with Retry in the viewer", async () => {
  const asked = openMissing({ setting: "automatic" });
  await screen.findByText("cover.png is unavailable");
  const retry = await screen.findByRole("button", { name: "Retry" });
  expect(asked).toEqual([]);
  fireEvent.click(retry);
  await waitFor(() => expect(asked).toHaveLength(1));
});

test("A version removed by cleanup is not asked for again", async () => {
  const asked = openMissing({ setting: "on_open", removed: true });
  await screen.findByText("cover.png is unavailable");
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull(),
  );
  expect(asked).toEqual([]);
});

test("Choosing an older version keeps the focus on it in the history", async () => {
  mockIPC((command, args) => {
    if (command === "artifact_open") {
      const { versionId } = args as { versionId?: string | null };
      const number = versionId === "version-1" ? 1 : 2;
      return {
        ...artifactView,
        current_version_id: "version-2",
        current_number: 2,
        next_number: 3,
        version_id: `version-${number}`,
        number,
      };
    }
    if (command === "artifact_versions")
      return [version(2, true), version(1, false)];
    if (command === "artifact_library") return { entries: [], total: 0 };
    return undefined;
  });
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ArtifactsPage
        places={{
          recall: <T,>() =>
            ({
              ...freshArtifactsPlace,
              open: { id: artifactView.id, version: null },
              history: true,
            }) as T,
          remember: () => {},
        }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );
  const older = await screen.findByRole("button", { name: /^v1/ });
  older.focus();
  fireEvent.click(older);
  await screen.findByText("Earlier version · v1");
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: /^v1/ }),
  );
});

test("a Design whose File was removed says so on its page and leads back to Artifacts", async () => {
  const view = {
    ...artifactView,
    artifact_type: "design",
    title: "Checkout",
    links: [],
    files: [
      {
        name: "index.html",
        role: "primary",
        primary: true,
        file_id: "file-1",
        filename: "index.html",
        size_bytes: 1,
        locator: "file-1/index.html",
        target: null,
        missing: "its File was removed",
        removed: true,
      },
    ],
  };
  mockIPC((command) => {
    if (command === "artifact_open") return view;
    if (command === "artifact_library") return { entries: [], total: 0 };
    return undefined;
  });
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ArtifactsPage
        places={{
          recall: <T,>() =>
            ({
              ...freshArtifactsPlace,
              open: { id: view.id, version: null },
            }) as T,
          remember: () => {},
        }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );
  await screen.findByText("This File was removed");
  screen.getByText("Checkout can no longer show its screens or pictures.");
  expect(screen.queryByRole("button", { name: /Retry/ })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Back to Artifacts" }));
  await waitFor(() =>
    expect(screen.queryByText("This File was removed")).toBeNull(),
  );
});

test("a Design with screens left keeps its canvas and names the one whose File was removed", async () => {
  const file = (name: string, removed: boolean) => ({
    name,
    role: "part",
    primary: name === "pay.html",
    file_id: `file-${name}`,
    filename: name,
    size_bytes: 1,
    locator: `file-${name}/${name}`,
    target: null,
    missing: removed ? "its File was removed" : null,
    removed,
  });
  const view = {
    ...artifactView,
    artifact_type: "design",
    title: "Checkout",
    links: [],
    files: [
      file("pay.html", false),
      file("bag.html", true),
      file("ticketd-design.json", false),
    ],
  };
  const secret = "a".repeat(64);
  mockIPC((command) => {
    if (command === "artifact_open") return view;
    if (command === "artifact_library") return { entries: [], total: 0 };
    if (command === "artifact_design")
      return {
        status: "ready",
        design: {
          screens: [
            {
              id: "pay",
              title: "Payment",
              width: 390,
              height: 844,
              destination: { file: "pay.html", query: "", hash: "" },
            },
          ],
          states: [],
          flows: [],
          omitted: [
            {
              list: "screens",
              entry: "bag",
              place: 1,
              name: "Bag",
              line: 2,
              problem: "Bag cannot be shown: its File was removed.",
              fix: "",
              left_out: true,
            },
          ],
        },
      };
    if (command === "open_artifact_preview")
      return {
        url: `http://127.0.0.1:4000/p/${secret}/pay.html`,
        origin: "http://127.0.0.1:4000",
        token: secret,
        nonce: secret,
        linkNonce: secret,
        pages: ["pay.html"],
      };
    return undefined;
  });
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ArtifactsPage
        places={{
          recall: <T,>() =>
            ({
              ...freshArtifactsPlace,
              open: { id: view.id, version: null },
            }) as T,
          remember: () => {},
        }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );
  // Beside the list it is only a picture; the whole window names what is gone.
  fireEvent.click(await screen.findByRole("button", { name: "Open" }));
  await screen.findByText(
    "Bag cannot be shown: its File was removed. The other screen is ready.",
  );
  expect(screen.queryByText("This File was removed")).toBeNull();
  expect(screen.queryByRole("button", { name: /Retry/ })).toBeNull();
});

test("closing Design Discussion with its close button puts typing back on the canvas", async () => {
  const view = {
    ...artifactView,
    artifact_type: "design",
    title: "Checkout",
    files: [
      {
        name: "pay.html",
        role: "primary",
        primary: true,
        file_id: "file-pay",
        filename: "pay.html",
        size_bytes: 1,
        locator: "file-pay/pay.html",
        target: null,
        missing: null,
      },
    ],
  };
  const secret = "a".repeat(64);
  mockIPC((command) => {
    if (command === "artifact_open") return view;
    if (command === "artifact_library") return { entries: [], total: 0 };
    if (command === "artifact_design")
      return {
        status: "ready",
        design: {
          screens: [
            {
              id: "pay",
              title: "Payment",
              width: 390,
              height: 844,
              destination: { file: "pay.html", query: "", hash: "" },
            },
          ],
          states: [],
          flows: [],
        },
      };
    if (command === "design_conversation")
      return { entries: [], chapters: [], before: null, open: 0 };
    if (command === "open_artifact_preview")
      return {
        url: `http://127.0.0.1:4000/p/${secret}/pay.html`,
        origin: "http://127.0.0.1:4000",
        token: secret,
        nonce: secret,
        linkNonce: secret,
        pages: ["pay.html"],
      };
    return undefined;
  });
  render(
    <TestReads>
      <ArtifactsPage
        places={{
          recall: <T,>() =>
            ({
              ...freshArtifactsPlace,
              expanded: true,
              open: { id: view.id, version: null },
            }) as T,
          remember: () => {},
        }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );

  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: /^Discussion/ }));
  const talk = screen.getByRole("complementary", { name: "Discussion" });
  const field = await within(talk).findByRole("textbox", { name: "Ask" });
  await user.click(
    within(talk).getByRole("button", { name: "Close Discussion" }),
  );
  expect(document.activeElement).toBe(field);
  await user.keyboard("A");
  expect(field).toHaveProperty("value", "A");
});

// A released version refuses its preview, so a canvas could show nothing.
test("a released Design with screens left says its File was removed", async () => {
  const file = (name: string, removed: boolean) => ({
    name,
    role: "part",
    primary: name === "pay.html",
    file_id: `file-${name}`,
    filename: name,
    size_bytes: 1,
    locator: `file-${name}/${name}`,
    target: null,
    missing: removed ? "its File was removed" : null,
    removed,
  });
  const view = {
    ...artifactView,
    artifact_type: "design",
    title: "Checkout",
    links: [],
    files: [
      file("pay.html", false),
      file("bag.html", true),
      file("ticketd-design.json", false),
    ],
  };
  mockIPC((command) => {
    if (command === "artifact_open") return view;
    if (command === "artifact_versions")
      return [{ ...version(1, true), removed: true }];
    if (command === "artifact_library") return { entries: [], total: 0 };
    return undefined;
  });
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ArtifactsPage
        places={{
          recall: <T,>() =>
            ({
              ...freshArtifactsPlace,
              open: { id: view.id, version: null },
            }) as T,
          remember: () => {},
        }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );
  await screen.findByText("This File was removed");
});

test("a Design keeps its library preview and selection when the window narrows", async () => {
  let resize: ((width: number) => void) | undefined;
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private readonly callback: ResizeObserverCallback) {}
      observe(target: Element) {
        if (target.classList.contains("artifacts-page")) {
          resize = (width) =>
            this.callback(
              [
                {
                  target,
                  contentRect: { width },
                } as ResizeObserverEntry,
              ],
              {} as ResizeObserver,
            );
        }
      }
      disconnect() {}
    },
  );
  const entries = [
    {
      ...entry("checkout"),
      title: "Checkout",
      artifact_type: "design" as const,
    },
    {
      ...entry("delivery"),
      title: "Delivery",
      artifact_type: "design" as const,
    },
    entry("notes"),
  ];
  mockIPC((command, args) => {
    if (command === "artifact_library")
      return { entries, total: entries.length };
    if (command === "artifact_open") {
      const { id } = args as { id: string };
      const item = entries.find((each) => each.id === id);
      if (item)
        return {
          ...artifactView,
          id,
          title: item.title,
          artifact_type: item.artifact_type,
          archived: false,
        };
    }
    if (command === "artifact_versions") return [];
    if (command === "artifact_design") return { status: "none" };
    return undefined;
  });
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ArtifactsPage
        places={{ recall: () => undefined, remember: () => {} }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );

  act(() => resize?.(480));
  const library = screen.getByRole("region", { name: "Artifacts" });
  const selected = await within(library).findByRole("button", {
    name: /^Checkout/,
  });
  await within(
    await screen.findByRole("region", { name: "Checkout" }),
  ).findByRole("button", { name: "Open" });
  expect(selected.getAttribute("aria-current")).toBe("true");

  const next = within(library).getByRole("button", { name: /^Delivery/ });
  fireEvent.click(next);
  const preview = await screen.findByRole("region", { name: "Delivery" });
  act(() => resize?.(900));
  act(() => resize?.(480));
  expect(screen.getByRole("region", { name: "Delivery" })).toBe(preview);
  expect(next.getAttribute("aria-current")).toBe("true");

  for (const name of ["Artifact details", "Expand Artifact", "Add favorite"])
    expect(screen.queryByRole("button", { name })).toBeNull();

  const page = preview.closest(".artifacts-page");
  act(() => resize?.(764));
  expect(page?.hasAttribute("data-discussion-covers")).toBe(true);
  act(() => resize?.(480));

  fireEvent.click(within(preview).getByRole("button", { name: "Open" }));
  const back = await screen.findByRole("button", { name: "Return to library" });
  expect(screen.queryByRole("region", { name: "Artifacts" })).toBeNull();

  expect(back.closest(".artifacts-page")).toBe(page);
  expect(page?.hasAttribute("data-discussion-covers")).toBe(true);
  // A 1024px window with the 260px navigation expanded still fits Discussion.
  act(() => resize?.(764));
  expect(page?.hasAttribute("data-discussion-covers")).toBe(false);
  act(() => resize?.(480));
  expect(page?.hasAttribute("data-discussion-covers")).toBe(true);

  fireEvent.click(back);
  const reopened = await screen.findByRole("region", { name: "Artifacts" });
  await waitFor(() =>
    expect(document.activeElement).toBe(
      within(reopened).getByRole("button", { name: /^Delivery/ }),
    ),
  );
  await within(screen.getByRole("region", { name: "Delivery" })).findByRole(
    "button",
    { name: "Open" },
  );

  fireEvent.click(
    within(reopened).getByRole("button", { name: /^Title notes/ }),
  );
  await screen.findByRole("region", { name: "Title notes" });
  expect(screen.queryByRole("region", { name: "Artifacts" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Back to library" }));
  await screen.findByRole("region", { name: "Checkout" });
});

test("the Add Artifact menu restores keyboard focus and starts New Design", async () => {
  const requestChat = vi.fn();
  mockIPC((command) => {
    if (command === "artifact_library") return { entries: [], total: 0 };
    return undefined;
  });
  render(
    <TestReads>
      <ChatRequestsContext
        value={{
          openRequest: null,
          chatRequest: null,
          requestChat,
          replaceWorkspace: () => {},
          workspaceGeneration: 0,
        }}
      >
        <ArtifactsPage
          places={{ recall: () => undefined, remember: () => {} }}
          onOpenChat={() => {}}
          links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
        />
      </ChatRequestsContext>
    </TestReads>,
  );
  const user = userEvent.setup();
  const add = screen.getByRole("button", { name: "Add Artifact" });
  add.focus();
  await user.keyboard("{ArrowDown}");
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("menuitem", { name: "New Design" }),
    ),
  );
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(
    screen.getByRole("menuitem", { name: "Add files…" }),
  );
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(add));
  expect(screen.queryByRole("menu")).toBeNull();

  await user.keyboard("{ArrowDown}");
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("menuitem", { name: "New Design" }),
    ),
  );
  await user.keyboard("{Enter}");
  expect(requestChat).toHaveBeenCalledExactlyOnceWith({
    kind: "new",
    start: { design: { record: null } },
  });
});

test("a version saved from the person's choice is not held on to", async () => {
  const view = { ...artifactView, links: [] };
  const attempt = {
    id: "attempt",
    artifact_id: view.id,
    title: view.title,
    artifact_type: view.artifact_type,
    number: 2,
    starting_version_id: "before",
    state: "unfinished",
    reason: "save_failed",
    error: "a newer version was saved first",
    error_code: "newer_version",
    note: null,
    agent: "Designer",
    chat_id: null,
    started_at: "2026-12-01T10:00:00Z",
    last_activity_at: "2026-12-01T10:05:00Z",
    planned: 1,
    done: 1,
    unit: null,
    missing: [],
    version_id: null,
  };
  const opened: unknown[] = [];
  let saved = false;
  mockIPC((command, args) => {
    if (command === "artifact_library")
      return { entries: [entry(view.id)], total: 1 };
    if (command === "artifact_open") {
      opened.push((args as { versionId: string | null }).versionId);
      return view;
    }
    if (command === "artifact_attempts") return saved ? [] : [attempt];
    if (command === "artifact_attempt")
      return { ...attempt, parts: [], files: [], design: null, chat: null };
    if (command === "retry_artifact_attempt") return { status: "conflict" };
    if (command === "finish_artifact_attempt") {
      saved = true;
      return { status: "saved", artifact_id: view.id, version_id: "newest" };
    }
    return undefined;
  });
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <ArtifactsPage
        places={{ recall: () => undefined, remember: () => {} }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Save again" }));
  fireEvent.click(
    await screen.findByRole("button", { name: /Apply to current/ }),
  );
  await waitFor(() => expect(saved).toBe(true));
  act(() => signal.change());
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "Save again" })).toBeNull(),
  );
  // Naming it would keep the viewer there when the next version comes.
  expect(opened).not.toContain("newest");
});
