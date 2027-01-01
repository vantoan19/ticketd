// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { TooltipProvider } from "@/components/ui/tooltip";
import type { Attachment, PreviewInfo } from "@/lib/api/attachments";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import {
  MainObjectTabsPanel,
  MainObjectTabsProvider,
  createOwnerTabsRegistry,
  type MainObjectOwner,
} from "./index";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (path: string, protocol: string) =>
    `${protocol}://localhost/${path}`,
  Channel: class {
    onmessage = () => {};
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView = () => {};
Element.prototype.hasPointerCapture = () => false;
Element.prototype.releasePointerCapture = () => {};

const WORKSPACE_ID = "ws-1";
const FILE_ID = "file-1";
const REV_ID = "rev-1";
const KEPT_TARGET = `${FILE_ID}~${REV_ID}`;
const KEPT_URI = `ticketd://attachment/${WORKSPACE_ID}/${KEPT_TARGET}`;
const LIVE_URI = `ticketd://attachment/${WORKSPACE_ID}/${FILE_ID}`;

const keptRevision = {
  id: REV_ID,
  filename: "report-v1.txt",
  size_bytes: 8,
  first_saved_at: "2026-12-01T10:00:00.000Z",
  saved_at: "2026-12-01T10:00:00.000Z",
  author: "Toan",
  label: "Report 1",
  current: false,
};

const keptSnapshot: Attachment = {
  id: FILE_ID,
  display_name: "Report",
  original_filename: "report-v1.txt",
  size_bytes: 8,
  kind: "local_snapshot",
  locator: `revision-${FILE_ID}-${REV_ID}/bytes/report-v1.txt`,
  purge_state: "retained",
};

const currentFile: Attachment = {
  id: FILE_ID,
  display_name: "Report",
  original_filename: "report-v16.txt",
  size_bytes: 9,
  kind: "local_snapshot",
  locator: `${FILE_ID}/bytes/report-v16.txt`,
  purge_state: "retained",
};

function textPreview(
  attachment: Attachment,
  text: string,
  status: PreviewInfo["status"] = "unsupported",
): PreviewInfo {
  return {
    attachment,
    status,
    media_type: null,
    message: null,
    can_open: true,
    text_excerpt: status === "missing" ? null : { text, truncated: false },
    usage: { total: 1, legacy_drafts_pending: false, entries: [] },
  };
}

function activePane() {
  const pane = document.querySelector<HTMLElement>("[data-tab-stage-active]");
  if (!pane) throw new Error("No active tab stage pane");
  return pane;
}

async function expectOpenAndExport(targetId: string, filename: string) {
  const bridge = vi.mocked(invoke);
  const openButton = within(activePane()).getByRole<HTMLButtonElement>(
    "button",
    { name: "Open externally" },
  );
  const exportButton = within(activePane()).getByRole<HTMLButtonElement>(
    "button",
    { name: "Export…" },
  );
  expect(openButton.disabled).toBe(false);
  expect(exportButton.disabled).toBe(false);

  fireEvent.click(openButton);
  await waitFor(() =>
    expect(bridge).toHaveBeenCalledWith("open_attachment", { id: targetId }),
  );
  // Wait for open_attachment to settle and clear busy before clicking Export.
  await waitFor(() => expect(exportButton.disabled).toBe(false));

  fireEvent.click(exportButton);
  await waitFor(() =>
    expect(save).toHaveBeenCalledWith({
      title: "Export file",
      defaultPath: filename,
    }),
  );
  await waitFor(() =>
    expect(bridge).toHaveBeenCalledWith("export_attachment", {
      id: targetId,
      destination: `/exports/${filename}`,
    }),
  );
}

function renderPanel(owner: MainObjectOwner, signal = fakeChangeSignal()) {
  const registry = createOwnerTabsRegistry();
  const store = registry.forOwner(owner);
  render(
    <TestReads signal={signal}>
      <TooltipProvider>
        <MainObjectTabsProvider registry={registry}>
          <MainObjectTabsPanel
            owner={owner}
            store={store}
            open
            width={640}
            canvasWidth={1280}
            expanded={false}
            onWidthChange={() => {}}
            onToggleExpand={() => {}}
            onOpenPanel={() => {}}
          />
        </MainObjectTabsProvider>
      </TooltipProvider>
    </TestReads>,
  );
  return { store, signal };
}

beforeEach(() => {
  unknownCommands.length = 0;
  vi.mocked(save).mockImplementation(async (options) =>
    options?.defaultPath ? `/exports/${options.defaultPath}` : null,
  );
});

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  expect(unknownCommands).toEqual([]);
});

test.each([
  { kind: "ticket", id: "t-1", label: "T-UB1013" },
  { kind: "plan", id: "p-1", label: "Six wrong-data bugs" },
] as const)(
  "from a $kind tab, a link to a kept version shows, opens, and exports that exact version",
  async (owner) => {
    const bridge = vi.mocked(invoke);
    bridge.mockImplementation(async (command, args) => {
      if (command === "attachment_workspace_id") return WORKSPACE_ID;
      if (command === "resolve_attachment_uri") {
        const uri = (args as { uri: string }).uri;
        if (uri === KEPT_URI)
          return { ...keptSnapshot, kept_version: keptRevision };
        return currentFile;
      }
      if (command === "attachment_availability") {
        return (args as { ids: string[] }).ids.map((id) => ({
          id,
          state: "downloaded",
          progress: null,
        }));
      }
      if (command === "attachment_preview") {
        const id = (args as { id: string }).id;
        return id === KEPT_TARGET
          ? textPreview(keptSnapshot, "Report 1")
          : textPreview(currentFile, "Report 16");
      }
      if (command === "open_attachment" || command === "export_attachment") {
        return null;
      }
      return bridgeDefault(command, args as { id?: string });
    });

    const { store } = renderPanel(owner);
    act(() => {
      store.open({
        kind: "attachment",
        title: "Kept report",
        target: { uri: KEPT_URI },
      });
    });

    const text = await within(activePane()).findByLabelText("Text of Report");
    expect(text.textContent).toBe("Report 1");
    expect(within(activePane()).queryByText("Report 16")).toBeNull();
    expect(activePane().querySelector(".main-tab-file-path")?.textContent).toBe(
      "report-v1.txt",
    );
    expect(
      bridge.mock.calls.filter(
        ([command, args]) =>
          command === "attachment_preview" &&
          (args as { id: string }).id === FILE_ID,
      ),
    ).toHaveLength(0);
    expect(
      bridge.mock.calls.filter(
        ([command]) => command === "attachment_availability",
      ),
    ).toHaveLength(0);

    await expectOpenAndExport(KEPT_TARGET, "report-v1.txt");
  },
);

test("an unpinned link still follows the current File after it changes", async () => {
  let latestFile = keptSnapshot;
  let latestText = "Report 1";
  const bridge = vi.mocked(invoke);
  bridge.mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return WORKSPACE_ID;
    if (command === "resolve_attachment_uri") return latestFile;
    if (command === "attachment_availability") {
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    }
    if (command === "attachment_preview") {
      return textPreview(latestFile, latestText);
    }
    if (command === "open_attachment" || command === "export_attachment") {
      return null;
    }
    return bridgeDefault(command, args as { id?: string });
  });

  const { store, signal } = renderPanel({ kind: "ticket", id: "t-2" });
  act(() => {
    store.open({
      kind: "attachment",
      title: "Live report",
      target: { uri: LIVE_URI },
    });
  });

  expect(
    (await within(activePane()).findByLabelText("Text of Report")).textContent,
  ).toBe("Report 1");
  expect(activePane().querySelector(".main-tab-file-path")?.textContent).toBe(
    "report-v1.txt",
  );

  latestFile = currentFile;
  latestText = "Report 16";
  await act(async () => signal.change());

  await waitFor(() =>
    expect(
      within(activePane()).getByLabelText("Text of Report").textContent,
    ).toBe("Report 16"),
  );
  expect(within(activePane()).queryByText("Report 1")).toBeNull();
  expect(activePane().querySelector(".main-tab-file-path")?.textContent).toBe(
    "report-v16.txt",
  );

  await expectOpenAndExport(FILE_ID, "report-v16.txt");
});

test("if only the kept version is missing, the tab says so, disables Open and Export, and never shows current contents", async () => {
  const bridge = vi.mocked(invoke);
  bridge.mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return WORKSPACE_ID;
    if (command === "resolve_attachment_uri") {
      return { ...keptSnapshot, kept_version: keptRevision };
    }
    if (command === "attachment_availability") {
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    }
    if (command === "attachment_preview") {
      const id = (args as { id: string }).id;
      return id === KEPT_TARGET
        ? textPreview(keptSnapshot, "", "missing")
        : textPreview(currentFile, "Report 16");
    }
    if (command === "sync_settings") {
      return {
        attachment_download: "manual",
        desktop_name: "Laptop",
        device_code: "LT",
        poll_interval_secs: 120,
      };
    }
    if (command === "open_attachment" || command === "export_attachment") {
      return null;
    }
    return bridgeDefault(command, args as { id?: string });
  });

  const { store } = renderPanel({ kind: "ticket", id: "t-3" });
  act(() => {
    store.open({
      kind: "attachment",
      title: "Kept report",
      target: { uri: KEPT_URI },
    });
  });

  await waitFor(() => {
    expect(
      within(activePane()).queryByText("Missing from this computer") ??
        within(activePane()).queryByLabelText("Text of Report"),
    ).toBeTruthy();
  });
  expect(
    within(activePane()).getByText("Missing from this computer"),
  ).toBeTruthy();
  expect(within(activePane()).queryByText("Report 16")).toBeNull();
  expect(
    within(activePane()).getByRole<HTMLButtonElement>("button", {
      name: "Open externally",
    }).disabled,
  ).toBe(true);
  expect(
    within(activePane()).getByRole<HTMLButtonElement>("button", {
      name: "Export…",
    }).disabled,
  ).toBe(true);
  expect(
    bridge.mock.calls.filter(
      ([command, args]) =>
        command === "attachment_preview" &&
        (args as { id: string }).id === FILE_ID,
    ),
  ).toHaveLength(0);
  expect(bridge).not.toHaveBeenCalledWith("open_attachment", expect.anything());
  expect(bridge).not.toHaveBeenCalledWith(
    "export_attachment",
    expect.anything(),
  );
});

test("if only the current File is missing or unavailable, the kept version still renders, opens, and exports", async () => {
  const bridge = vi.mocked(invoke);
  bridge.mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return WORKSPACE_ID;
    if (command === "resolve_attachment_uri") {
      return { ...keptSnapshot, kept_version: keptRevision };
    }
    if (command === "attachment_availability") {
      throw new Error("Current storage unavailable");
    }
    if (command === "attachment_preview") {
      const id = (args as { id: string }).id;
      return id === KEPT_TARGET
        ? textPreview(keptSnapshot, "Report 1")
        : textPreview(currentFile, "", "missing");
    }
    if (command === "open_attachment" || command === "export_attachment") {
      return null;
    }
    return bridgeDefault(command, args as { id?: string });
  });

  const { store } = renderPanel({ kind: "plan", id: "p-2" });
  act(() => {
    store.open({
      kind: "attachment",
      title: "Kept report",
      target: { uri: KEPT_URI },
    });
  });

  await waitFor(() => {
    expect(
      activePane().querySelector(".attachment-preview-loading"),
    ).toBeNull();
  });
  expect(
    (await within(activePane()).findByLabelText("Text of Report")).textContent,
  ).toBe("Report 1");
  await expectOpenAndExport(KEPT_TARGET, "report-v1.txt");
});

test("if only the current File is marked purged while the kept version is retained, the kept version still renders, opens, and exports", async () => {
  const bridge = vi.mocked(invoke);
  bridge.mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return WORKSPACE_ID;
    if (command === "resolve_attachment_uri") {
      return {
        ...keptSnapshot,
        purge_state: "purged",
        kept_version: keptRevision,
      };
    }
    if (command === "attachment_availability") {
      throw new Error("Current file purged");
    }
    if (command === "attachment_preview") {
      const id = (args as { id: string }).id;
      return id === KEPT_TARGET
        ? textPreview({ ...keptSnapshot, purge_state: "retained" }, "Report 1")
        : textPreview({ ...currentFile, purge_state: "purged" }, "", "missing");
    }
    if (command === "open_attachment" || command === "export_attachment") {
      return null;
    }
    return bridgeDefault(command, args as { id?: string });
  });

  const { store } = renderPanel({ kind: "ticket", id: "t-4" });
  act(() => {
    store.open({
      kind: "attachment",
      title: "Kept report",
      target: { uri: KEPT_URI },
    });
  });

  await waitFor(() => {
    expect(
      activePane().querySelector(".attachment-preview-loading"),
    ).toBeNull();
  });
  expect(
    (await within(activePane()).findByLabelText("Text of Report")).textContent,
  ).toBe("Report 1");
  await expectOpenAndExport(KEPT_TARGET, "report-v1.txt");
});

test("switching from a live tab to a kept-version tab while the live response resolves late does not overwrite the kept version", async () => {
  const lateLivePreview = deferred<PreviewInfo>();
  const bridge = vi.mocked(invoke);
  bridge.mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return WORKSPACE_ID;
    if (command === "resolve_attachment_uri") {
      const uri = (args as { uri: string }).uri;
      if (uri === KEPT_URI)
        return { ...keptSnapshot, kept_version: keptRevision };
      return currentFile;
    }
    if (command === "attachment_availability") {
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    }
    if (command === "attachment_preview") {
      const id = (args as { id: string }).id;
      return id === KEPT_TARGET
        ? textPreview(keptSnapshot, "Report 1")
        : lateLivePreview.promise;
    }
    if (command === "open_attachment" || command === "export_attachment") {
      return null;
    }
    return bridgeDefault(command, args as { id?: string });
  });

  const { store } = renderPanel({ kind: "ticket", id: "t-5" });
  act(() => {
    store.open({
      kind: "attachment",
      title: "Live report",
      target: { uri: LIVE_URI },
    });
  });

  await waitFor(() =>
    expect(bridge).toHaveBeenCalledWith("attachment_preview", {
      workspace: WORKSPACE_ID,
      id: FILE_ID,
    }),
  );

  act(() => {
    store.open({
      kind: "attachment",
      title: "Kept report",
      target: { uri: KEPT_URI },
    });
  });

  await waitFor(() => {
    expect(
      activePane().querySelector(".attachment-preview-loading"),
    ).toBeNull();
  });
  expect(
    within(activePane()).getByLabelText("Text of Report").textContent,
  ).toBe("Report 1");

  await act(async () => {
    lateLivePreview.resolve(textPreview(currentFile, "Report 16"));
  });

  expect(
    within(activePane()).getByLabelText("Text of Report").textContent,
  ).toBe("Report 1");
  expect(within(activePane()).queryByText("Report 16")).toBeNull();
  expect(activePane().querySelector(".main-tab-file-path")?.textContent).toBe(
    "report-v1.txt",
  );

  await expectOpenAndExport(KEPT_TARGET, "report-v1.txt");
});

test("a Plan's file tab compares its kept and current versions without closing the tab", async () => {
  const currentId = "rev-current";
  const previousFile = {
    ...currentFile,
    original_filename: "report-v15.txt",
    locator: `${FILE_ID}/bytes/report-v15.txt`,
  };
  let latestFile = previousFile;
  let latestId = "rev-previous";
  const before = "# print --color\nred blue";
  const now = "# print --plain\nblue red";
  const nowPreview = deferred<PreviewInfo>();
  const comparablePreview = (file: Attachment): PreviewInfo => ({
    ...textPreview(file, ""),
    text: { total_bytes: 16, shown_bytes: 16, partial: false },
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const id = (args as { id?: string } | undefined)?.id;
    if (command === "attachment_workspace_id") return WORKSPACE_ID;
    if (command === "resolve_attachment_uri") return latestFile;
    if (command === "attachment_history" && id === FILE_ID)
      return [
        {
          ...keptRevision,
          id: latestId,
          label: latestId === currentId ? "Latest report" : null,
          current: true,
          filename: latestFile.original_filename,
        },
        keptRevision,
      ];
    if (command === "attachment_preview") {
      if (id === `${FILE_ID}~${currentId}`) return nowPreview.promise;
      const payload = id === KEPT_TARGET ? keptSnapshot : latestFile;
      return comparablePreview(payload);
    }
    if (command === "attachment_text")
      return new TextEncoder().encode(id === KEPT_TARGET ? before : now);
    if (command === "open_attachment")
      throw new Error("No default application");
    if (command === "export_attachment") return null;
    return bridgeDefault(command, args as { id?: string });
  });
  const { store, signal } = renderPanel({ kind: "plan", id: "plan-compare" });
  act(() => {
    store.open({
      kind: "attachment",
      title: "Live report",
      target: { uri: LIVE_URI },
    });
  });
  const history = await within(activePane()).findByRole(
    "button",
    { name: "History" },
    { timeout: 1500 },
  );
  fireEvent.click(history);
  fireEvent.click(
    await within(activePane()).findByRole("button", { name: /Report 1/ }),
  );
  await within(activePane()).findByRole("button", { name: "Compare" });
  latestFile = currentFile;
  latestId = currentId;
  await act(async () => signal.change());
  await within(activePane()).findByRole("button", { name: /Latest report/ });
  const compare = await within(activePane()).findByRole("button", {
    name: "Compare",
  });
  fireEvent.click(compare);
  const group = await within(activePane()).findByRole("group", {
    name: "File comparison",
  });
  expect(
    within(activePane()).getByRole<HTMLButtonElement>("button", {
      name: "Open externally",
    }).disabled,
  ).toBe(true);
  expect(
    within(activePane()).getByRole<HTMLButtonElement>("button", {
      name: "Export…",
    }).disabled,
  ).toBe(true);
  await act(async () => nowPreview.resolve(comparablePreview(currentFile)));
  const beforeText = await within(group).findByRole("region", {
    name: "Before text",
  });
  const nowText = within(group).getByRole("region", { name: "Now text" });
  expect(beforeText.textContent).toBe(before.replace("\n", ""));
  expect(beforeText.querySelector("del")?.textContent).toBe("--color");
  expect(nowText.textContent).toBe(now.replace("\n", ""));
  expect(nowText.querySelector("ins")?.textContent).toBe("--plain");
  expect(beforeText.querySelectorAll("del")[1]?.textContent).toBe("red ");
  expect(nowText.querySelectorAll("ins")[1]?.textContent).toBe(" red");
  expect(invoke).toHaveBeenCalledWith("attachment_text", {
    workspace: WORKSPACE_ID,
    id: `${FILE_ID}~${currentId}`,
  });
  expect(document.activeElement).toBe(group);
  fireEvent.click(
    within(activePane()).getByRole("button", { name: "Open externally" }),
  );
  await within(group).findByText("Couldn't open the file");
  fireEvent.click(
    within(activePane()).getByRole("button", { name: "Export…" }),
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("export_attachment", {
      id: `${FILE_ID}~${currentId}`,
      destination: `/exports/${currentFile.original_filename}`,
    }),
  );
  fireEvent.keyDown(group, { key: "Escape" });
  expect(
    within(activePane()).queryByRole("group", { name: "File comparison" }),
  ).toBeNull();
  expect(document.activeElement).toBe(compare);
});
