// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { QuickCaptureApp } from "./QuickCaptureApp";

/** Gives a staged video an address to preview from, which jsdom cannot. */
function stubObjectUrls() {
  vi.stubGlobal(
    "URL",
    class extends URL {
      static createObjectURL = () => "blob:recording";
      static revokeObjectURL = vi.fn();
    },
  );
}

afterEach(() => {
  cleanup();
  clearMocks();
  vi.unstubAllGlobals();
});
import type {
  QuickCaptureClient,
  QuickCaptureSubmitInput,
  QuickCaptureSubmitResult,
} from "./client";

function makeClient(
  overrides: Partial<QuickCaptureClient> = {},
): QuickCaptureClient {
  return {
    context: vi.fn(async () => ({
      activeProjectId: "proj-1",
      uploadLimit: 100 * 1024 * 1024,
      interactiveCaptureSupported: true,
      displayCaptureSupported: false,
      platform: "macos",
    })),
    projects: vi.fn(async () => [
      {
        id: "proj-1",
        name: "Ticketd",
        path: "/repo/ticketd",
        paths: ["/repo/ticketd"],
        remote: null,
        archived: false,
      },
      {
        id: "proj-2",
        name: "Docs",
        path: "/repo/docs",
        paths: ["/repo/docs"],
        remote: null,
        archived: false,
      },
    ]),
    plans: vi.fn(async () => [
      {
        id: "plan-1",
        name: "Tray icon and Quick Capture",
        purpose: "",
        archived: false,
        spec_document_id: null,
      },
    ]),
    tags: vi.fn(async () => ["bug", "ui"]),
    noteTags: vi.fn(async () => []),
    submit: vi.fn(
      async (
        input: QuickCaptureSubmitInput,
      ): Promise<QuickCaptureSubmitResult> => ({
        kind: input.kind,
        reference: input.kind === "ticket" ? "T-AA42" : null,
        documentId: input.kind === "document" ? "doc-1" : null,
        attachmentCount: input.images.length,
        queuedForDrive: false,
      }),
    ),
    hide: vi.fn(async () => {}),
    setBlurGuard: vi.fn(async () => {}),
    resize: vi.fn(async () => {}),
    captureScreenshot: vi.fn(async () => ({
      status: "captured" as const,
      filename: "screenshot-1.png",
      dataBase64: "iVBORw0KGgo=",
      byteSize: 2048,
    })),
    captureDisplay: vi.fn(async () => null),
    recordDisplay: vi.fn(async () => null),
    screenCapturePermission: vi.fn(async () => ({
      supported: true,
      status: "granted" as const,
    })),
    openScreenCaptureSettings: vi.fn(async () => {}),
    settings: vi.fn(async () => ({
      trayEnabled: true,
      keepInTrayOnClose: true,
      shortcut: "Alt+Shift+T",
    })),
    setSettings: vi.fn(async (s) => s),
    shortcutStatus: vi.fn(async () => ({
      configured: "Alt+Shift+T",
      active: true,
      error: null,
    })),
    setActiveProject: vi.fn(async () => {}),
    notifyCreated: vi.fn(async () => {}),
    ...overrides,
  };
}

/** Quick Capture on Windows, where the page captures the screen itself. */
const onWindows: Partial<QuickCaptureClient> = {
  context: vi.fn(async () => ({
    activeProjectId: null,
    uploadLimit: 100 * 1024 * 1024,
    interactiveCaptureSupported: false,
    displayCaptureSupported: true,
    platform: "windows",
  })),
};

describe("QuickCaptureApp", () => {
  it("records the screen from a small bar and attaches the recording to the kept draft", async () => {
    stubObjectUrls();
    const user = userEvent.setup();
    let finish: (reachedLimit: boolean) => void = () => {};
    const stop = vi.fn(() => finish(false));
    const client = makeClient({
      ...onWindows,
      recordDisplay: vi.fn(async () => ({
        stop,
        finished: new Promise<{ file: File; reachedLimit: boolean }>((done) => {
          finish = (reachedLimit) =>
            done({
              file: new File(["film"], "recording-1.webm", {
                type: "video/webm",
              }),
              reachedLimit,
            });
        }),
      })),
    });
    render(<QuickCaptureApp client={client} />);
    await user.type(screen.getByRole("textbox", { name: "Note" }), "It jumps");
    await user.click(await screen.findByRole("button", { name: "Record" }));

    const stopButton = await screen.findByRole("button", { name: "Stop" });
    fireEvent.keyDown(stopButton, { key: "Escape" });
    expect(client.hide).not.toHaveBeenCalled();
    // fireEvent answers false when the page keeps the engine from acting on it.
    expect(fireEvent.keyDown(stopButton, { key: "F5" })).toBe(false);
    expect(fireEvent.keyDown(stopButton, { key: "r", ctrlKey: true })).toBe(
      false,
    );
    expect(fireEvent.contextMenu(stopButton)).toBe(false);
    expect(fireEvent.keyDown(stopButton, { key: "Enter" })).toBe(true);
    await user.click(stopButton);
    await screen.findByRole("button", { name: "Preview recording-1.webm" });
    // Blank space offers no engine menu, and so no Refresh; a text field does.
    expect(fireEvent.contextMenu(document.body)).toBe(false);
    expect(
      fireEvent.contextMenu(screen.getByRole("textbox", { name: "Note" })),
    ).toBe(true);
    // Stopping gives the keyboard back, and the recording is not saved yet.
    expect(fireEvent.keyDown(document.body, { key: "F5" })).toBe(false);
    expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
    await user.click(
      screen.getByRole("button", { name: "Save to Scratchpad" }),
    );

    await waitFor(() => expect(client.submit).toHaveBeenCalled());
    expect(vi.mocked(client.submit).mock.calls[0]![0]).toMatchObject({
      body: "It jumps",
      images: [{ filename: "recording-1.webm", dataBase64: btoa("film") }],
    });
    await waitFor(() =>
      expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:recording"),
    );
  });

  it("attaches a recording that stopped at the limit and says so", async () => {
    stubObjectUrls();
    const user = userEvent.setup();
    const client = makeClient({
      ...onWindows,
      recordDisplay: vi.fn(async () => ({
        stop: vi.fn(),
        finished: Promise.resolve({
          file: new File(["film"], "recording-1.webm", { type: "video/webm" }),
          reachedLimit: true,
        }),
      })),
    });
    render(<QuickCaptureApp client={client} />);
    await user.click(await screen.findByRole("button", { name: "Record" }));
    expect((await screen.findByRole("status")).textContent).toContain("limit");
    screen.getByText("recording-1.webm");
  });

  it.each(["Screenshot", "Record"])(
    "keeps the draft when no screen is chosen for %s",
    async (action) => {
      const user = userEvent.setup();
      const client = makeClient(onWindows);
      render(<QuickCaptureApp client={client} />);
      const note = screen.getByRole<HTMLTextAreaElement>("textbox", {
        name: "Note",
      });
      await user.type(note, "Keep me");
      await user.click(await screen.findByRole("button", { name: action }));
      expect((await screen.findByRole("status")).textContent).toContain(
        "No screen or window was chosen",
      );
      expect(note.value).toBe("Keep me");
      expect(client.captureScreenshot).not.toHaveBeenCalled();
    },
  );

  it.each(["Screenshot", "Record"])("says why %s failed", async (action) => {
    const user = userEvent.setup();
    const fails = vi.fn(async () => {
      throw new Error("The screen gave no picture.");
    });
    const client = makeClient({
      ...onWindows,
      captureDisplay: fails,
      recordDisplay: fails,
    });
    render(<QuickCaptureApp client={client} />);
    await user.click(await screen.findByRole("button", { name: action }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "The screen gave no picture.",
    );
  });

  it("keeps the web engine's own wording out of a failure", async () => {
    const user = userEvent.setup();
    const fails = vi.fn(async () => {
      throw new DOMException("Could not start source", "NotReadableError");
    });
    const client = makeClient({ ...onWindows, recordDisplay: fails });
    render(<QuickCaptureApp client={client} />);
    await user.click(await screen.findByRole("button", { name: "Record" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain(
      "The system could not start the capture.",
    );
    expect(alert.textContent).not.toContain("Could not start source");
  });

  it("attaches only videos ticketd can play", async () => {
    stubObjectUrls();
    render(<QuickCaptureApp client={makeClient()} />);
    fireEvent.change(screen.getByLabelText("Attach images or videos"), {
      target: {
        files: [
          new File(["a"], "clip.mkv", { type: "video/x-matroska" }),
          new File(["b"], "phone.mov", { type: "video/quicktime" }),
        ],
      },
    });
    await screen.findByRole("button", { name: "Preview phone.mov" });
    expect(screen.queryByText("clip.mkv")).toBeNull();
  });

  it("lays No preview under a staged video, for when the engine draws nothing", async () => {
    stubObjectUrls();
    render(<QuickCaptureApp client={makeClient()} />);
    fireEvent.change(screen.getByLabelText("Attach images or videos"), {
      target: {
        files: [new File(["b"], "phone.mov", { type: "video/quicktime" })],
      },
    });
    const card = await screen.findByRole("button", {
      name: "Preview phone.mov",
    });
    const video = card.querySelector("video")!;
    // What makes WebKit draw the first frame.
    expect(video.getAttribute("preload")).toBe("auto");
    expect(video.getAttribute("src")).toBe("blob:recording#t=0.001");
    // The words wait, so a video that is still loading does not flash them.
    expect(card.textContent).toBe("");
    await waitFor(() => expect(card.textContent).toBe("No preview"));
  });

  it("offers Record only where the page can capture the screen", async () => {
    render(<QuickCaptureApp client={makeClient()} />);
    await screen.findByRole("button", { name: "Screenshot" });
    expect(screen.queryByRole("button", { name: "Record" })).toBeNull();
  });

  it("offers tags under # in a note and sends the chosen one", async () => {
    const user = userEvent.setup();
    const client = makeClient({
      noteTags: vi.fn(async () => [
        { name: "paper", color: "teal" as const, grouped: false, used: true },
      ]),
    });
    render(<QuickCaptureApp client={client} />);
    await waitFor(() => expect(client.noteTags).toHaveBeenCalled());
    const body = screen.getByRole<HTMLTextAreaElement>("textbox", {
      name: "Note",
    });
    await user.type(body, "Kraft #pa");
    await screen.findByRole("option", { name: "paper" });
    await user.keyboard("{Enter}");
    expect(body.value).toBe("Kraft");
    await user.keyboard("{Meta>}{Enter}{/Meta}");
    await waitFor(() =>
      expect(client.submit).toHaveBeenCalledWith(
        expect.objectContaining({ tags: ["paper"] }),
      ),
    );
  });

  it("defaults Ticket Project from main window active project and hides Project in Document mode", async () => {
    const user = userEvent.setup();
    const client = makeClient();
    render(<QuickCaptureApp client={client} />);
    await userEvent
      .setup()
      .click(screen.getByRole("radio", { name: "Ticket" }));

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Project: Ticketd" }),
      ).toBeTruthy();
    });

    await user.click(screen.getByRole("radio", { name: "Document" }));
    expect(screen.queryByRole("button", { name: /^Project:/ })).toBeNull();
    expect(screen.getByRole("button", { name: "Plan: No Plan" })).toBeTruthy();
  });

  it("grows the native window when a staged image exceeds the visible capture body", async () => {
    const observations = new Map<Element, ResizeObserverCallback>();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(private callback: ResizeObserverCallback) {}
        observe(element: Element) {
          observations.set(element, this.callback);
        }
        disconnect() {
          observations.clear();
        }
      },
    );
    const geometry = vi
      .spyOn(HTMLElement.prototype, "getBoundingClientRect")
      .mockImplementation(function (this: HTMLElement) {
        if (this.matches(".qc-root")) return new DOMRect(0, 0, 580, 248);
        const contentHeight =
          this.matches(".qc-content") && this.querySelector(".qc-file-card")
            ? 245
            : 151;
        return new DOMRect(0, 0, 580, contentHeight);
      });
    try {
      const client = makeClient();
      const user = userEvent.setup();
      const { container } = render(<QuickCaptureApp client={client} />);
      await userEvent
        .setup()
        .click(screen.getByRole("radio", { name: "Ticket" }));
      expect(client.resize).toHaveBeenLastCalledWith(248);

      await user.click(
        await screen.findByRole("button", { name: "Screenshot" }),
      );
      await screen.findByRole("button", { name: "Preview screenshot-1.png" });
      const content = container.querySelector(".qc-content")!;
      observations.get(content)?.([], {} as ResizeObserver);

      expect(client.resize).toHaveBeenLastCalledWith(342);
    } finally {
      geometry.mockRestore();
      vi.unstubAllGlobals();
    }
  });

  it("stages multiple screenshots and pasted images, allows removal, and submits with Cmd+Enter", async () => {
    const user = userEvent.setup();
    let captureCount = 0;
    const client = makeClient({
      captureScreenshot: vi.fn(async () => {
        captureCount += 1;
        return {
          status: "captured" as const,
          filename: `screenshot-${captureCount}.png`,
          dataBase64: "iVBORw0KGgo=",
          byteSize: 2048,
        };
      }),
    });
    render(<QuickCaptureApp client={client} />);
    await userEvent
      .setup()
      .click(screen.getByRole("radio", { name: "Ticket" }));

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Screenshot" })).toBeTruthy();
    });

    // Capture two screenshots
    await user.click(screen.getByRole("button", { name: "Screenshot" }));
    await waitFor(() => {
      expect(screen.getByText("screenshot-1.png")).toBeTruthy();
    });
    await user.click(screen.getByRole("button", { name: "Screenshot" }));
    await waitFor(() => {
      expect(screen.getByText("screenshot-2.png")).toBeTruthy();
    });

    // Paste an image from clipboard
    const pasted = new File(["pngbytes"], "pasted.png", { type: "image/png" });
    const titleInput = screen.getByLabelText("Ticket title");
    fireEvent.paste(titleInput, {
      clipboardData: {
        items: [
          {
            kind: "file",
            type: "image/png",
            getAsFile: () => pasted,
          },
        ],
      },
    });
    await waitFor(() => {
      expect(screen.getByText("pasted.png")).toBeTruthy();
    });

    // Remove the first screenshot, leaving screenshot-2.png and pasted.png
    await user.click(
      screen.getByRole("button", { name: "Remove screenshot-1.png" }),
    );
    expect(screen.queryByText("screenshot-1.png")).toBeNull();

    // Type title and body, then submit via Cmd+Enter
    await user.type(titleInput, "Fix menu bar spacing");
    await user.type(screen.getByLabelText("Notes"), "Captured from macOS.");
    fireEvent.keyDown(titleInput, { key: "Enter", metaKey: true });

    await waitFor(() => {
      expect(client.submit).toHaveBeenCalledTimes(1);
    });

    const submitted = (client.submit as ReturnType<typeof vi.fn>).mock
      .calls[0]?.[0] as QuickCaptureSubmitInput;
    expect(submitted.kind).toBe("ticket");
    expect(submitted.title).toBe("Fix menu bar spacing");
    expect(submitted.projectId).toBe("proj-1");
    expect(submitted.openAfter).toBe(false);
    expect(submitted.images.map((img) => img.filename)).toEqual([
      "screenshot-2.png",
      "pasted.png",
    ]);
    expect(submitted.images.every((img) => Boolean(img.id))).toBe(true);
    expect(client.notifyCreated).toHaveBeenCalledTimes(1);
  });

  it("supports Create & open and preserves draft on Esc or submit error with safe retry", async () => {
    const user = userEvent.setup();
    let failOnce = true;
    const client = makeClient({
      submit: vi.fn(async (input) => {
        if (failOnce) {
          failOnce = false;
          throw new Error("Workspace is read-only");
        }
        return {
          kind: input.kind,
          reference: "T-AA99",
          documentId: null,
          attachmentCount: 0,
          queuedForDrive: false,
        };
      }),
    });
    render(<QuickCaptureApp client={client} />);
    await userEvent
      .setup()
      .click(screen.getByRole("radio", { name: "Ticket" }));

    const title = screen.getByLabelText("Ticket title");
    await user.type(title, "Keep draft on error");

    // Esc hides without discarding the draft
    fireEvent.keyDown(title, { key: "Escape" });
    expect(client.hide).toHaveBeenCalledTimes(1);
    expect((title as HTMLInputElement).value).toBe("Keep draft on error");

    // First submit fails -> inline error shown, draft preserved
    await user.click(screen.getByRole("button", { name: "Create & open" }));
    await waitFor(() => {
      expect(screen.getByRole("alert")).toBeTruthy();
    });
    expect((title as HTMLInputElement).value).toBe("Keep draft on error");

    // Retry reuses the same requestId and succeeds
    await user.click(screen.getByRole("button", { name: "Create & open" }));
    await waitFor(() => {
      expect((title as HTMLInputElement).value).toBe("");
    });
    const firstCall = (client.submit as ReturnType<typeof vi.fn>).mock
      .calls[0]?.[0] as QuickCaptureSubmitInput;
    const secondCall = (client.submit as ReturnType<typeof vi.fn>).mock
      .calls[1]?.[0] as QuickCaptureSubmitInput;
    expect(firstCall.requestId).toBe(secondCall.requestId);
    expect(secondCall.openAfter).toBe(true);
  });

  it("shows inline Screen Recording permission banner when capture reports permission-denied", async () => {
    const user = userEvent.setup();
    const client = makeClient({
      captureScreenshot: vi.fn(async () => ({
        status: "permission-denied" as const,
      })),
    });
    render(<QuickCaptureApp client={client} />);
    await userEvent
      .setup()
      .click(screen.getByRole("radio", { name: "Ticket" }));
    const notes = screen.getByRole("textbox", { name: "Notes" });
    await user.type(notes, "Keep this note");

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Screenshot" })).toBeTruthy();
    });
    await user.click(screen.getByRole("button", { name: "Screenshot" }));

    await waitFor(() => {
      expect(screen.getByText("Screen capture needs permission")).toBeTruthy();
    });
    await user.click(
      screen.getByRole("button", { name: "Open System Settings" }),
    );
    expect(client.openScreenCaptureSettings).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole("button", { name: "Not now" }));
    expect(screen.queryByText("Screen capture needs permission")).toBeNull();
    expect(document.activeElement).toBe(notes);
    await user.keyboard(" and keep writing");
    expect((notes as HTMLTextAreaElement).value).toBe(
      "Keep this note and keep writing",
    );
  });

  it("announces canceled screen selection and lets the user capture again without losing notes", async () => {
    const user = userEvent.setup();
    const client = makeClient();
    vi.mocked(client.captureScreenshot).mockResolvedValueOnce({
      status: "cancelled",
    });
    render(<QuickCaptureApp client={client} />);
    await userEvent
      .setup()
      .click(screen.getByRole("radio", { name: "Ticket" }));
    const notes = screen.getByRole("textbox", { name: "Notes" });
    await user.type(notes, "Keep these notes");
    await user.click(await screen.findByRole("button", { name: "Screenshot" }));

    const status = await screen.findByRole("status");
    expect(status.textContent).toContain("Screenshot canceled");
    expect((notes as HTMLTextAreaElement).value).toBe("Keep these notes");
    await user.click(screen.getByRole("button", { name: "Screenshot" }));
    await screen.findByRole("button", { name: "Preview screenshot-1.png" });
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("returns keyboard focus to the staged image after closing its preview with Escape", async () => {
    const user = userEvent.setup();
    const client = makeClient();
    render(<QuickCaptureApp client={client} />);
    await userEvent
      .setup()
      .click(screen.getByRole("radio", { name: "Ticket" }));
    await user.click(await screen.findByRole("button", { name: "Screenshot" }));
    const preview = await screen.findByRole("button", {
      name: "Preview screenshot-1.png",
    });
    preview.focus();
    await user.keyboard("{Enter}");
    await screen.findByRole("dialog");

    await user.keyboard("{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(preview));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(client.hide).not.toHaveBeenCalled();
  });

  it("allows discarding the draft explicitly", async () => {
    const user = userEvent.setup();
    const client = makeClient();
    render(<QuickCaptureApp client={client} />);
    await userEvent
      .setup()
      .click(screen.getByRole("radio", { name: "Ticket" }));

    await user.type(screen.getByLabelText("Ticket title"), "Temporary note");
    expect(screen.queryByRole("button", { name: "Discard" })).toBeNull();
    // Closing keeps the draft, which the window then offers to discard.
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Discard" }));
    expect(
      (screen.getByLabelText("Ticket title") as HTMLInputElement).value,
    ).toBe("");
  });

  it("opens on Note, where the first line becomes the title and comes back", async () => {
    const user = userEvent.setup();
    const client = makeClient();
    render(<QuickCaptureApp client={client} />);
    const note = () =>
      screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Note" });
    expect(document.activeElement).toBe(note());
    expect(screen.queryByRole("textbox", { name: /title/ })).toBeNull();

    await user.type(note(), "Ask Kozo Mill{Enter}{Enter}The 80 g sheet");
    await user.keyboard("{Meta>}2{/Meta}");
    expect(
      screen.getByRole<HTMLInputElement>("textbox", { name: "Ticket title" })
        .value,
    ).toBe("Ask Kozo Mill");
    await user.keyboard("{Meta>}1{/Meta}");
    expect(note().value).toBe("Ask Kozo Mill\n\nThe 80 g sheet");
  });

  it("saves a note to Scratchpad with Cmd+Enter and leaves the notification to the desktop", async () => {
    const user = userEvent.setup();
    const client = makeClient();
    render(<QuickCaptureApp client={client} />);
    const save = screen.getByRole<HTMLButtonElement>("button", {
      name: "Save to Scratchpad",
    });
    expect(save.disabled).toBe(true);

    await user.type(
      screen.getByRole("textbox", { name: "Note" }),
      "A quieter shop page{Meta>}{Enter}{/Meta}",
    );
    await waitFor(() => expect(client.submit).toHaveBeenCalledTimes(1));
    expect(vi.mocked(client.submit).mock.calls[0]![0]).toMatchObject({
      kind: "note",
      title: "",
      body: "A quieter shop page",
      projectId: null,
      planId: null,
      tags: [],
      openAfter: false,
    });
    expect(client.notifyCreated).not.toHaveBeenCalled();
  });

  it.each(["is closed", "is saved"])(
    "focuses the note when reopened after a Ticket that %s",
    async (how) => {
      mockIPC(() => null, { shouldMockEvents: true });
      const user = userEvent.setup();
      const client = makeClient();
      render(<QuickCaptureApp client={client} />);
      await act(() => new Promise((done) => setTimeout(done, 50)));
      await user.click(screen.getByRole("radio", { name: "Ticket" }));
      if (how === "is saved") {
        await user.type(
          screen.getByRole("textbox", { name: "Ticket title" }),
          "Print samples{Meta>}{Enter}{/Meta}",
        );
        await waitFor(() => expect(client.submit).toHaveBeenCalled());
      } else await user.keyboard("{Escape}");

      // The desktop's open event: the timers run before the next render, as
      // they can in the window.
      vi.useFakeTimers();
      await act(async () => {
        await emit("ticketd://quick-capture-open", {
          seq: 1,
          mode: null,
          startScreenshot: false,
          activeProjectId: null,
        });
        vi.runOnlyPendingTimers();
      });
      act(() => void vi.runOnlyPendingTimers());
      vi.useRealTimers();

      expect(document.activeElement).toBe(
        screen.getByRole("textbox", { name: "Note" }),
      );
    },
  );
});
