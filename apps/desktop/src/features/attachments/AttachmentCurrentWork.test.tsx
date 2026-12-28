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
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import type {
  AttachmentBrowseRow,
  AttachmentFamily,
  AttachmentHome,
} from "@/lib/api/attachments";
import { bridgeDefault, mockFileViewReads } from "@/test/bridge-defaults";
import { setPreference } from "@/lib/preferences";
import { useReplaced } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { AttachmentLibrary } from "./AttachmentLibrary";
import { AttachmentPreview } from "./AttachmentPreview";
import { freshFilesPlace } from "./files-place";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  localStorage.clear();
});

const plan = { id: "release-plan", name: "Release", archived: false };
const home = {
  kind: "ticket",
  id: "review-ticket",
  reference: "T-REVIEW",
  title: "Review the release",
  status: "In review",
  plan,
} satisfies AttachmentHome;
function row(name: string, id = name): AttachmentBrowseRow {
  return {
    attachment: {
      id,
      display_name: name,
      original_filename: "trace.log",
      size_bytes: 4,
      kind: "local_snapshot",
      locator: `${id}/bytes/trace.log`,
    },
    family: "text",
    home,
    used_in: 1,
    legacy_drafts_pending: false,
    pdf_pages: null,
    opened: true,
    last_opened_at: "2026-11-28T00:00:00.000Z",
  };
}

function compactGroup(
  files: AttachmentBrowseRow[],
  source: AttachmentHome = home,
) {
  return {
    plan,
    files: files.slice(0, 3),
    stacks: [
      {
        source,
        members: files.map(({ attachment, opened }) => ({
          id: attachment.id,
          unread: !opened,
          local: attachment.kind === "local_snapshot",
        })),
        newest: "2026-11-28T00:00:00.000Z",
        has_tags: false,
      },
    ],
  };
}

test("the Files pane clears the opened file's dot and leaves other rows unread", async () => {
  const first = row("Baseline trace", "baseline");
  const second = row("Follow-up trace", "follow-up");
  const files = [first, second].map((file) => ({
    ...file,
    pdf_pages: null,
    opened: false,
    last_opened_at: null,
  }));
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "current_work_attachments") {
      return {
        current: files.length,
        groups: [{ plan, files }],
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    }
    if (command === "attachment_preview") {
      return {
        attachment: first.attachment,
        status: "unsupported",
        message: null,
        media_type: null,
        can_open: false,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    }
    if (command === "record_attachment_open") return "2026-11-28T12:45:00.000Z";
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  const baseline = await screen.findByRole("button", {
    name: "Baseline trace",
  });
  expect(
    screen.getByRole("button", {
      name: "Baseline trace",
      description: /Not opened yet/,
    }),
  ).toBe(baseline);
  fireEvent.click(baseline);
  expect(
    await screen.findByRole("heading", { name: "Baseline trace" }),
  ).toBeTruthy();
  await waitFor(() => {
    expect(
      screen.queryByRole("button", {
        name: "Baseline trace",
        description: /Not opened yet/,
      }),
    ).toBeNull();
  });
  expect(
    screen.getByRole("button", {
      name: "Follow-up trace",
      description: /Not opened yet/,
    }),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Baseline trace" })).toBe(baseline);
});

test("Files opens on Current work, remembers group folds, and switches to Recent", async () => {
  const planned = row("Release trace");
  mockFileViewReads(async (command, args) => {
    if (command === "current_work_attachments") {
      const folded = (
        args as { foldedGroups?: string[] } | undefined
      )?.foldedGroups?.includes(plan.id);
      return {
        current: 2,
        groups: [
          folded
            ? { plan, files: [], folded_count: 1 }
            : { plan, files: [planned] },
          { plan: null, files: [row("Open work trace")] },
        ],
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    }
    if (command === "browse_attachments") return [row("Most recent trace")];
    return bridgeDefault(command);
  });
  const view = render(<AttachmentLibrary />, { wrapper: TestReads });
  expect(
    await screen.findByRole("radio", { name: /Current work\s*2/ }),
  ).toHaveProperty("ariaChecked", "true");
  const release = screen.getByRole("button", { name: /Release\s*1/ });
  expect(release.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByRole("button", { name: /Open tickets\s*1/ })).toBeTruthy();
  const file = screen.getByRole("button", { name: "Release trace" });
  expect(file.tabIndex).toBe(-1);
  expect(release.tabIndex).toBe(0);
  release.focus();
  fireEvent.keyDown(release, { key: "ArrowDown" });
  expect(document.activeElement).toBe(file);
  fireEvent.keyDown(file, { key: "k" });
  expect(document.activeElement).toBe(release);
  fireEvent.keyDown(release, { key: "ArrowLeft" });
  expect(release.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("button", { name: "Release trace" })).toBeNull();
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith(
      "current_work_attachments",
      expect.objectContaining({ foldedGroups: [plan.id] }),
    ),
  );
  expect(screen.getByRole("button", { name: /Release\s*1/ })).toBe(release);
  expect(document.activeElement).toBe(release);
  expect(invoke).not.toHaveBeenCalledWith(
    "search_attachments",
    expect.anything(),
  );
  view.unmount();

  render(<AttachmentLibrary />, { wrapper: TestReads });
  expect(
    (await screen.findByRole("button", { name: /Release\s*1/ })).getAttribute(
      "aria-expanded",
    ),
  ).toBe("false");
  expect(screen.queryByRole("button", { name: "Release trace" })).toBeNull();
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  expect(
    await screen.findByRole("button", { name: "Most recent trace" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("radio", { name: /Current work\s*2/ }));
  expect(screen.getByRole("button", { name: "Open work trace" })).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Most recent trace" }),
  ).toBeNull();
  const folded = screen.getByRole("button", { name: /Release\s*1/ });
  folded.focus();
  fireEvent.keyDown(folded, { key: "ArrowRight" });
  const expanded = await screen.findByRole("button", { name: "Release trace" });
  expect(document.activeElement).toBe(folded);
  fireEvent.keyDown(folded, { key: "ArrowDown" });
  expect(document.activeElement).toBe(expanded);
});

test("a failed fold keeps the header focused and other rows available for retry", async () => {
  let busy = false;
  mockFileViewReads(async (command) => {
    if (command !== "current_work_attachments") return bridgeDefault(command);
    if (busy) throw new Error("Workspace is busy");
    return {
      current: 2,
      groups: [
        { plan, files: [row("Release trace")] },
        { plan: null, files: [row("Open work trace")] },
      ],
      finished: 0,
      unused: 0,
      unused_size_bytes: 0,
    };
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  const header = await screen.findByRole("button", { name: /Release\s*1/ });
  busy = true;
  header.focus();
  fireEvent.keyDown(header, { key: "ArrowLeft" });
  const failure = await screen.findByRole("alert");
  expect(document.activeElement).toBe(header);
  expect(screen.getByRole("button", { name: "Open work trace" })).toBeTruthy();
  busy = false;
  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(screen.getByRole("button", { name: /Release\s*1/ })).toBe(header);

  // Returning to an old fold combination must not reuse a cached row set.
  vi.mocked(invoke).mockClear();
  fireEvent.keyDown(header, { key: "ArrowRight" });
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("current_work_attachments", undefined),
  );
});

test("file rows name the file and tell when and where they were added", async () => {
  const now = new Date(2026, 10, 28, 18, 0);
  vi.setSystemTime(now);
  const pictureName =
    "Release candidate final screenshot – the Files list in dark mode.png";
  const today = new Date(2026, 10, 28, 9, 42);
  const thisWeek = new Date(2026, 10, 25, 8, 0);
  const earlier = new Date(2026, 10, 12, 8, 0);
  const dated = (
    name: string,
    filename: string,
    family: AttachmentFamily,
    size: number,
    addedAt: Date,
  ) => {
    const file = row(name, filename);
    return {
      ...file,
      family,
      attachment: {
        ...file.attachment,
        original_filename: filename,
        size_bytes: size,
        added_at: addedAt.toISOString(),
      },
    };
  };
  const files = [
    dated(pictureName, "files-dark.png", "image", 4096, today),
    {
      ...dated(
        "Build archive",
        "build.zip",
        "archive",
        11 * 1024 ** 2,
        thisWeek,
      ),
      home: {
        kind: "document",
        id: "spec",
        title: "Release spec",
        plan,
        spec: true,
      },
    },
    {
      ...dated("QA notes", "QA.txt", "text", 472, earlier),
      home: {
        kind: "document",
        id: "qa",
        title: "QA guide",
        plan,
        spec: false,
      },
    },
  ];
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "current_work_attachments") {
      return {
        current: files.length,
        groups: [{ plan, files }],
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    }
    return bridgeDefault(command);
  });
  try {
    render(<AttachmentLibrary />, { wrapper: TestReads });
    const picture = await screen.findByRole("button", { name: pictureName });
    // One line, cut in the middle; the two parts still spell the whole name.
    expect(picture.querySelector(".attachment-name-line")?.textContent).toBe(
      pictureName,
    );
    expect(
      screen.getByRole("button", {
        name: pictureName,
        // A picture says its type and size too.
        description: new RegExp(
          `^${today.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })} · .+ · T-REVIEW$`,
        ),
      }),
    ).toBe(picture);
    expect(
      screen.getByRole("button", {
        name: "Build archive",
        description: `${thisWeek.toLocaleDateString(undefined, { weekday: "short" })} · ZIP · 11 MB · Spec`,
      }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", {
        name: "QA notes",
        description: `${earlier.toLocaleDateString(undefined, { day: "numeric", month: "short" })} · Text · 472 B · QA guide`,
      }),
    ).toBeTruthy();
  } finally {
    vi.useRealTimers();
  }
});

test("four files from one home share a row and three files keep their rows", async () => {
  const now = new Date(2026, 10, 28, 18, 0);
  const newest = new Date(2026, 10, 28, 9, 42);
  vi.setSystemTime(now);
  const releaseFiles = ["Before", "After", "Dark", "Light"].map((name) => {
    const file = row(name);
    return {
      ...file,
      attachment: {
        ...file.attachment,
        ...(name === "Dark" && { added_at: newest.toISOString() }),
      },
    };
  });
  const notes = ["Questions", "Answers", "Summary"].map((name) => ({
    ...row(name),
    home: {
      kind: "document",
      id: "review-notes",
      title: "Review notes",
      plan,
      spec: false,
    },
  }));
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "current_work_attachments") {
      return {
        current: 7,
        groups: [{ plan, files: [...releaseFiles, ...notes] }],
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    }
    return bridgeDefault(command);
  });
  try {
    render(<AttachmentLibrary />, { wrapper: TestReads });
    const stack = await screen.findByRole("button", {
      name: /Review the release.*4 files/,
      expanded: false,
    });
    expect(
      screen.getByRole("button", {
        name: /Review the release.*4 files/,
        description: `4 files · ${newest.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })} · T-REVIEW`,
      }),
    ).toBe(stack);
    expect(screen.queryByRole("button", { name: "Before" })).toBeNull();
    expect(screen.getByRole("button", { name: "Questions" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Answers" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Summary" })).toBeTruthy();
    const group = screen.getByRole("button", { name: /Release\s*7/ });
    group.focus();
    fireEvent.keyDown(group, { key: "ArrowDown" });
    expect(document.activeElement).toBe(stack);
    fireEvent.keyDown(stack, { key: "j" });
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Questions" }),
    );
  } finally {
    vi.useRealTimers();
  }
});

test.each([4, 1001])(
  "a folded stack of %i images checks just the three thumbnails",
  async (count) => {
    const files = Array.from({ length: count }, (_, index) => ({
      ...row(`Screenshot ${index + 1}`, `image-${index + 1}`),
      family: "image" as const,
      opened: index !== count - 1,
    }));
    const requests: string[][] = [];
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "current_work_attachments") {
        return {
          current: count,
          groups: [compactGroup(files)],
          finished: 0,
          unused: 0,
          unused_size_bytes: 0,
        };
      }
      if (command === "attachment_availability" && args && "ids" in args) {
        const ids = args.ids as string[];
        requests.push(ids);
        return ids.map((id) => ({
          id,
          state: "not_downloaded",
          progress: null,
        }));
      }
      return bridgeDefault(command);
    });
    const signal = fakeChangeSignal();
    render(
      <TestReads signal={signal}>
        <AttachmentLibrary />
      </TestReads>,
    );
    const stack = await screen.findByRole("button", {
      name: `Review the release, ${count} files`,
      description: /Not opened yet/,
      expanded: false,
    });
    await act(async () => {});
    expect(invoke).not.toHaveBeenCalledWith(
      "attachment_contact_sheet",
      expect.anything(),
    );
    expect(requests.map((ids) => ids.length)).toEqual([3]);
    expect(requests[0]).toEqual(["image-1", "image-2", "image-3"]);

    const group = screen.getByRole("button", {
      name: `Release ${count.toLocaleString("en-US")}`,
    });
    group.focus();
    fireEvent.keyDown(group, { key: "ArrowDown" });
    expect(document.activeElement).toBe(stack);
    stack.focus();
    fireEvent.keyDown(stack, { key: "ArrowUp" });
    expect(document.activeElement).toBe(group);
    fireEvent.keyDown(group, { key: "ArrowLeft" });
    expect(group.getAttribute("aria-expanded")).toBe("false");
    expect(stack.isConnected).toBe(false);

    requests.length = 0;
    act(() => signal.change());
    await act(async () => {});
    expect(requests).toEqual([]);
    fireEvent.keyDown(group, { key: "ArrowRight" });
    await waitFor(() => {
      expect(requests).toEqual([["image-1", "image-2", "image-3"]]);
    });
  },
);

test("the stack folds by chevron and arrow keys and remembers its open state", async () => {
  const files = ["Before", "After", "Dark", "Light"].map((name) => row(name));
  let progress = 40;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "current_work_attachments") {
      return {
        current: files.length,
        groups: [{ plan, files }],
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    }
    if (command === "attachment_availability" && args && "ids" in args) {
      const ids = args.ids as string[];
      return ids.includes("Light")
        ? [{ id: "Light", state: "downloading", progress }]
        : [];
    }
    return bridgeDefault(command);
  });
  const stackName = /Review the release.*4 files/;
  const signal = fakeChangeSignal();
  const view = render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  const stack = await screen.findByRole("button", {
    name: stackName,
    expanded: false,
  });
  fireEvent.click(
    screen.getByRole("button", { name: "Expand stack for Review the release" }),
  );
  expect(screen.getByRole("button", { name: stackName, expanded: true })).toBe(
    stack,
  );
  expect(within(stack).getByText("T-REVIEW")).toBeTruthy();
  expect(within(stack).getByRole("img", { name: "In review" })).toBeTruthy();
  expect(document.activeElement).toBe(stack);
  expect(
    (
      await screen.findByRole("progressbar", { name: "Downloading Light" })
    ).getAttribute("aria-valuenow"),
  ).toBe("40");
  fireEvent.keyDown(stack, { key: "ArrowDown" });
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Before" }),
  );
  fireEvent.keyDown(screen.getByRole("button", { name: "Before" }), {
    key: "j",
  });
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "After" }),
  );
  fireEvent.click(
    screen.getByRole("button", {
      name: "Collapse stack for Review the release",
    }),
  );
  expect(document.activeElement).toBe(stack);
  expect(stack.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("button", { name: "Before" })).toBeNull();
  progress = 65;
  act(() => signal.change());
  await act(async () => {});
  fireEvent.keyDown(stack, { key: "ArrowRight" });
  expect(stack.getAttribute("aria-expanded")).toBe("true");
  await waitFor(() =>
    expect(
      screen
        .getByRole("progressbar", { name: "Downloading Light" })
        .getAttribute("aria-valuenow"),
    ).toBe("65"),
  );
  view.unmount();

  render(<AttachmentLibrary />, { wrapper: TestReads });
  const remembered = await screen.findByRole("button", {
    name: stackName,
    expanded: true,
  });
  expect(screen.getByRole("button", { name: "Before" })).toBeTruthy();
  remembered.focus();
  fireEvent.keyDown(remembered, { key: "ArrowLeft" });
  expect(remembered.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("button", { name: "Before" })).toBeNull();
});

test("rows in view ask once, together, which stored copies are gone", async () => {
  const files = ["Here", "Gone", "Away"].map((name) => row(name));
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: id === "Away" ? "not_downloaded" : "downloaded",
        progress: null,
      }));
    if (command === "current_work_attachments")
      return {
        current: files.length,
        groups: [{ plan, files }],
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    if (command === "missing_attachments") return ["Gone"];
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  await screen.findByRole("button", { name: "Gone", description: /Missing/ });
  expect(screen.getAllByText("Missing")).toHaveLength(1);
  // A copy that is only in the sync storage is not lost, so nothing is asked about it.
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "missing_attachments")
      .map(([, args]) => args),
  ).toEqual([{ ids: ["Here", "Gone"] }]);
});

test("a long group checks where only the files it shows are stored", async () => {
  const files = Array.from({ length: 12 }, (_, index) => ({
    ...row(`File ${index + 1}`),
    home: { ...home, id: `ticket-${index}` },
  }));
  const asked: string[] = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_availability") {
      const { ids } = args as { ids: string[] };
      asked.push(...ids);
      return ids.map((id) => ({ id, state: "downloaded", progress: null }));
    }
    if (command === "current_work_attachments")
      return {
        current: files.length,
        groups: [{ plan, files }],
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  const more = await screen.findByRole("button", { name: "Show 4 more" });
  await waitFor(() => expect(asked).toHaveLength(8));
  fireEvent.click(more);
  await waitFor(() =>
    expect(asked).toEqual(files.map(({ attachment }) => attachment.id)),
  );
});

test("a stack stays unread until its final file opens in the viewer", async () => {
  const last = {
    ...row("Light"),
    pdf_pages: null,
    opened: false,
    last_opened_at: null,
  };
  const dark = row("Dark");
  const files = [row("Before"), row("After"), dark, last];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "current_work_attachments") {
      return {
        current: files.length,
        groups: [{ plan, files }],
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    }
    if (command === "attachment_preview") {
      const id = args && "id" in args ? args.id : undefined;
      return {
        attachment: files.find((file) => file.attachment.id === id)?.attachment,
        status: "unsupported",
        message: null,
        media_type: null,
        can_open: false,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    }
    return bridgeDefault(command);
  });
  const view = render(
    <>
      <AttachmentLibrary />
    </>,
    { wrapper: TestReads },
  );
  const name = /Review the release.*4 files/;
  const stack = await screen.findByRole("button", { name, expanded: false });
  expect(
    screen.getByRole("button", { name, description: /Not opened yet/ }),
  ).toBe(stack);
  fireEvent.keyDown(stack, { key: "ArrowRight" });
  expect(
    screen.getByRole("button", {
      name,
      expanded: true,
      description: /Not opened yet/,
    }),
  ).toBe(stack);

  const onClose = vi.fn();
  function withViewer(target: AttachmentBrowseRow["attachment"]) {
    view.rerender(
      <>
        <AttachmentLibrary />
        <AttachmentPreview
          target={{ id: target.id }}
          onClose={onClose}
          browse={{
            files: files.map(({ attachment }) => attachment),
            onSelect: withViewer,
          }}
        />
      </>,
    );
  }
  withViewer(dark.attachment);
  const darkViewer = await screen.findByRole("dialog", { name: "Dark" });
  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("attachment_preview", {
      workspace: "workspace-test",
      id: last.attachment.id,
    });
  });
  fireEvent.click(within(darkViewer).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(onClose).toHaveBeenCalled());
  view.rerender(
    <>
      <AttachmentLibrary />
    </>,
  );
  expect(
    screen.getByRole("button", {
      name,
      expanded: true,
      description: /Not opened yet/,
    }),
  ).toBe(stack);
  expect(
    screen.getByRole("button", {
      name: "Light",
      description: /Not opened yet/,
    }),
  ).toBeTruthy();

  withViewer(last.attachment);
  const lightViewer = await screen.findByRole("dialog", { name: "Light" });
  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("record_attachment_open", {
      workspace: "workspace-test",
      id: last.attachment.id,
    });
  });
  fireEvent.click(within(lightViewer).getByRole("button", { name: "Close" }));
  view.rerender(
    <>
      <AttachmentLibrary />
    </>,
  );
  expect(
    screen.queryByRole("button", { name, description: /Not opened yet/ }),
  ).toBeNull();
  expect(screen.getByRole("button", { name, expanded: true })).toBe(stack);
});

test("Finished work and Unused load on opening, page in, and offer Clean up", async () => {
  const finished = Array.from({ length: 51 }, (_, i) => ({
    ...row(`Finished file ${i + 1}`),
    home: { ...home, id: `finished-ticket-${i}`, status: "Done" },
  }));
  const unused = Array.from({ length: 51 }, (_, i) => ({
    ...row(`Unused file ${i + 1}`),
    home: null,
    used_in: 0,
  }));
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "current_work_attachments")
      return {
        current: 0,
        groups: [],
        finished: finished.length,
        unused: unused.length,
        unused_size_bytes: 204,
      };
    if (
      command === "finished_attachments" ||
      command === "unused_attachments"
    ) {
      const records = command === "finished_attachments" ? finished : unused;
      const offset = Number((args as { offset?: number })?.offset);
      return records.slice(offset, offset + 50);
    }
    if (command === "attachment_cleanup_reviews") return [];
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  const finishedFold = await screen.findByRole("button", {
    name: /Finished work\s*51/,
  });
  const unusedFold = screen.getByRole("button", {
    name: /Unused · 204 B\s*51/,
  });
  expect(finishedFold.getAttribute("aria-expanded")).toBe("false");
  expect(unusedFold.getAttribute("aria-expanded")).toBe("false");
  const more = screen.getByRole("button", { name: "More library actions" });
  fireEvent.pointerDown(more, { button: 0, ctrlKey: false });
  const menu = await screen.findByRole("menu");
  expect(
    within(menu).getByRole("menuitem", {
      name: /^Clean up unused files…\s*51$/,
    }),
  ).toBeTruthy();
  fireEvent.keyDown(menu, { key: "Escape" });
  expect(invoke).not.toHaveBeenCalledWith(
    "finished_attachments",
    expect.anything(),
  );
  expect(invoke).not.toHaveBeenCalledWith(
    "unused_attachments",
    expect.anything(),
  );

  fireEvent.click(finishedFold);
  expect(
    await screen.findByRole("button", { name: "Finished file 1" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /Show 1 more/ }));
  expect(
    await screen.findByRole("button", { name: "Finished file 51" }),
  ).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("finished_attachments", {
    limit: 50,
    offset: 50,
  });
  fireEvent.click(finishedFold);

  fireEvent.click(unusedFold);
  expect(
    await screen.findByRole("button", { name: "Unused file 1" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /Show 1 more/ }));
  expect(
    await screen.findByRole("button", { name: "Unused file 51" }),
  ).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("unused_attachments", {
    limit: 50,
    offset: 50,
  });
  const list = screen.getByRole("region", { name: "Files" });
  expect(within(list).queryByText(/Drop files anywhere/)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Clean up…" }));
  expect(
    await screen.findByRole("dialog", { name: "Clean up unused files" }),
  ).toBeTruthy();
});

test("Unused pages past an older Current work count", async () => {
  const unused = Array.from({ length: 51 }, (_, index) => ({
    ...row(`Unused file ${index + 1}`),
    home: null,
    used_in: 0,
  }));
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "current_work_attachments")
      return {
        current: 0,
        groups: [],
        finished: 0,
        unused: 50,
        unused_size_bytes: 200,
      };
    if (command === "unused_attachments" && args && "offset" in args) {
      const offset = Number(args.offset);
      return unused.slice(offset, offset + 50);
    }
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(
    await screen.findByRole("button", { name: /Unused · 200 B\s*50/ }),
  );
  await screen.findByRole("button", { name: "Unused file 1" });
  fireEvent.click(screen.getByRole("button", { name: "Show 50 more files" }));
  await screen.findByRole("button", { name: "Unused file 51" });
});

test("a compact Current work stack reads its members only when it opens", async () => {
  const files = Array.from({ length: 4 }, (_, index) => ({
    ...row(`Trace ${index + 1}`),
    opened: index !== 3,
  }));
  const memberReads: unknown[] = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "current_work_attachments")
      return {
        groups: [compactGroup(files)],
        current: files.length,
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    if (command === "attachment_contact_sheet") {
      memberReads.push(args);
      return files;
    }
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary />, { wrapper: TestReads });
  const stack = await screen.findByRole("button", {
    name: "Review the release, 4 files",
    description: /Not opened yet/,
  });
  expect(memberReads).toEqual([]);
  stack.focus();
  fireEvent.keyDown(stack, { key: "ArrowRight" });
  const last = await screen.findByRole("button", { name: "Trace 4" });
  fireEvent.keyDown(stack, { key: "ArrowDown" });
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Trace 1" }),
  );
  expect(
    within(screen.getByRole("list", { name: home.title })).getAllByRole(
      "button",
      {
        name: /^Trace [1-4]$/,
      },
    ),
  ).toEqual(
    files.map(({ attachment }) =>
      screen.getByRole("button", { name: attachment.display_name }),
    ),
  );
  expect(last.isConnected).toBe(true);
  expect(memberReads).toEqual([{ source: { kind: "ticket", id: home.id } }]);
  fireEvent.keyDown(stack, { key: "ArrowLeft" });
  expect(screen.queryByRole("button", { name: "Trace 4" })).toBeNull();
});

test("stack retries stay local and a replaced Workspace discards pending members", async () => {
  const first = Array.from({ length: 4 }, (_, index) =>
    row(`Old trace ${index + 1}`),
  );
  const otherHome = { ...home, id: "other-home", title: "Another ticket" };
  const other = Array.from({ length: 4 }, (_, index) => ({
    ...row(`Other trace ${index + 1}`),
    home: otherHome,
  }));
  const replacement = Array.from({ length: 4 }, (_, index) =>
    row(`New trace ${index + 1}`, first[index]!.attachment.id),
  );
  const signal = fakeChangeSignal();
  let replaced = false;
  let readAttempts = 0;
  let replyToOldWorkspace: (() => void) | undefined;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "current_work_attachments")
      return {
        groups: replaced
          ? [compactGroup(replacement)]
          : [
              {
                plan,
                files: [...first.slice(0, 3), ...other.slice(0, 3)],
                stacks: [
                  ...compactGroup(first).stacks,
                  ...compactGroup(other, otherHome).stacks,
                ],
              },
            ],
        current: replaced ? 4 : 8,
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    if (command === "attachment_contact_sheet") {
      if (
        args &&
        "source" in args &&
        (args.source as { id: string }).id === otherHome.id
      )
        return other;
      if (replaced) return replacement;
      readAttempts += 1;
      if (readAttempts === 1) throw new Error("read failed");
      if (readAttempts === 2) return first;
      return new Promise((resolve) => {
        replyToOldWorkspace = () => resolve(first);
      });
    }
    return bridgeDefault(command);
  });
  function Workspace() {
    const replace = useReplaced();
    return (
      <>
        <button
          onClick={() => {
            replaced = true;
            void replace();
          }}
        >
          Replace Workspace
        </button>
        <AttachmentLibrary />
      </>
    );
  }
  render(
    <TestReads signal={signal}>
      <Workspace />
    </TestReads>,
  );
  const stack = await screen.findByRole("button", {
    name: "Review the release, 4 files",
  });
  fireEvent.keyDown(stack, { key: "ArrowRight" });
  const retry = await screen.findByRole("button", { name: "Retry" });
  fireEvent.keyDown(
    screen.getByRole("button", { name: "Another ticket, 4 files" }),
    { key: "ArrowRight" },
  );
  await screen.findByRole("button", { name: "Other trace 4" });
  fireEvent.click(retry);
  await screen.findByRole("button", { name: "Old trace 4" });
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  act(() => signal.change());
  await waitFor(() => expect(replyToOldWorkspace).toBeDefined());
  fireEvent.click(screen.getByRole("button", { name: "Replace Workspace" }));
  await screen.findByRole("button", { name: "New trace 4" });
  expect(
    screen.queryByRole("button", { name: "Another ticket, 4 files" }),
  ).toBeNull();
  await act(async () => replyToOldWorkspace?.());
  expect(screen.queryByRole("button", { name: "Old trace 4" })).toBeNull();
  expect(screen.getByRole("button", { name: "New trace 4" })).toBeTruthy();
});

test("a remembered stack member preserves the navigator Tab stop and scroll while rows load", async () => {
  const files = Array.from({ length: 4 }, (_, index) =>
    row(`Trace ${index + 1}`),
  );
  let answer: (() => void) | undefined;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "current_work_attachments")
      return {
        groups: [compactGroup(files)],
        current: files.length,
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    if (command === "attachment_contact_sheet")
      return new Promise((resolve) => {
        answer = () => resolve(files);
      });
    return bridgeDefault(command);
  });
  const stackId = `stack:plan:${plan.id}:ticket:${home.id}`;
  setPreference("fileGroups", { [stackId]: true });
  setPreference("openFiles", "split");
  const places = {
    recall: () => ({
      ...freshFilesPlace,
      scroll: 150,
      open: files.at(-1)!.attachment,
      openStackId: stackId,
    }),
    remember: vi.fn(),
    forget: vi.fn(),
  } as NonNullable<Parameters<typeof AttachmentLibrary>[0]["places"]>;
  const { container } = render(<AttachmentLibrary places={places} />, {
    wrapper: TestReads,
  });
  const scroller = container.querySelector<HTMLElement>(
    ".attachment-list-scroll",
  )!;
  let top = 0;
  Object.defineProperties(scroller, {
    clientHeight: { value: 100 },
    scrollHeight: {
      get: () =>
        screen.queryByRole("button", { name: "Trace 4" }) ? 300 : 100,
    },
    scrollTop: {
      get: () => top,
      set: (offset: number) => {
        top = Math.min(offset, scroller.scrollHeight - scroller.clientHeight);
      },
    },
  });
  const stack = await screen.findByRole("button", {
    name: "Review the release, 4 files",
    expanded: true,
  });
  await waitFor(() => expect(answer).toBeDefined());
  expect(stack.tabIndex).toBe(0);
  expect(scroller.scrollTop).toBe(0);
  await act(async () => answer?.());
  const selected = await screen.findByRole("button", { name: "Trace 4" });
  expect(selected.tabIndex).toBe(0);
  expect(stack.tabIndex).toBe(-1);
  expect(scroller.scrollTop).toBe(150);
});

test("a folded stack retains download progress if the next expanded storage read fails", async () => {
  const files = Array.from({ length: 4 }, (_, index) =>
    row(`Trace ${index + 1}`),
  );
  const requested: unknown[] = [];
  let failExpanded = false;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "current_work_attachments")
      return {
        groups: [compactGroup(files)],
        current: files.length,
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    if (command === "attachment_contact_sheet") return files;
    if (command === "attachment_availability") {
      const ids = (args as { ids: string[] }).ids;
      requested.push(ids);
      if (!ids.includes("Trace 4")) return [];
      if (failExpanded) throw new Error("Storage unavailable");
      return [{ id: "Trace 4", state: "downloading", progress: 43 }];
    }
    return bridgeDefault(command);
  });
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  const stack = await screen.findByRole("button", {
    name: "Review the release, 4 files",
  });
  await waitFor(() =>
    expect(requested).toEqual([["Trace 1", "Trace 2", "Trace 3"]]),
  );
  fireEvent.keyDown(stack, { key: "ArrowRight" });
  const progress = { name: "Downloading Trace 4" };
  expect(
    (await screen.findByRole("progressbar", progress)).getAttribute(
      "aria-valuenow",
    ),
  ).toBe("43");
  fireEvent.keyDown(stack, { key: "ArrowLeft" });
  await act(async () => signal.change());
  expect(requested.at(-1)).toEqual(["Trace 1", "Trace 2", "Trace 3"]);
  expect(screen.queryByRole("progressbar", progress)).toBeNull();
  failExpanded = true;
  await act(async () => fireEvent.keyDown(stack, { key: "ArrowRight" }));
  await waitFor(() => expect(requested.at(-1)).toEqual(["Trace 4"]));
  expect(
    (await screen.findByRole("progressbar", progress)).getAttribute(
      "aria-valuenow",
    ),
  ).toBe("43");
});

test.each(["current", "recent"] as const)(
  "a folded %s stack with mixed Files selects the same three image stills",
  async (view) => {
    const files = ["note.txt", "first.png", "second.png", "third.png"].map(
      (filename): AttachmentBrowseRow => {
        const file = row(filename);
        return {
          ...file,
          family: filename.endsWith(".png") ? "image" : "text",
          attachment: { ...file.attachment, original_filename: filename },
        };
      },
    );
    const group = { ...compactGroup(files), files: files.slice(1) };
    const reads: string[][] = [];
    mockFileViewReads(async (command, args) => {
      if (command === "current_work_attachments")
        return {
          groups: [group],
          current: files.length,
          finished: 0,
          unused: 0,
          unused_size_bytes: 0,
        };
      if (command === "browse_attachments") return files;
      if (command === "attachment_availability") {
        const { ids } = args as { ids: string[] };
        reads.push(ids);
        return ids.map((id) => ({
          id,
          state: "not_downloaded",
          progress: null,
        }));
      }
      return bridgeDefault(command);
    });
    const places = {
      recall: () => ({ ...freshFilesPlace, view }),
      remember: vi.fn(),
      forget: vi.fn(),
    } as NonNullable<Parameters<typeof AttachmentLibrary>[0]["places"]>;
    render(<AttachmentLibrary places={places} />, { wrapper: TestReads });
    expect(
      await screen.findByRole("button", {
        name: "Review the release, 4 files",
        expanded: false,
      }),
    ).toBeTruthy();
    await waitFor(() =>
      expect(reads).toEqual([["first.png", "second.png", "third.png"]]),
    );
  },
);

test("a row folded away is not the keyboard's stop, and closing its file brings it back", async () => {
  // A ticket each, so the files do not stack into one row.
  const files = Array.from({ length: 12 }, (_, index) => ({
    ...row(`Trace ${index + 1}`),
    home: { ...home, id: `ticket-${index}`, reference: `T-TR${index}` },
  }));
  mockFileViewReads(async (command, args) => {
    if (command === "current_work_attachments")
      return {
        current: files.length,
        groups: [{ plan, files }],
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    if (command === "attachment_availability") return [];
    if (command === "attachment_preview")
      return {
        attachment: files.at(-1)!.attachment,
        status: "unsupported",
        message: null,
        media_type: null,
        can_open: false,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return bridgeDefault(command, args);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(await screen.findByRole("button", { name: "Show 4 more" }));
  fireEvent.click(screen.getByRole("button", { name: "Trace 12" }));
  const opened = await screen.findByRole("heading", { name: "Trace 12" });
  const fewer = screen.getByRole("button", { name: "Show fewer" });
  fireEvent.click(fewer);
  const list = screen.getByRole("region", { name: "Files" });
  expect(list.querySelector("[tabindex='0']")).toBeTruthy();
  fireEvent.keyDown(opened, { key: "Escape" });
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Trace 12" }),
    ),
  );
});
