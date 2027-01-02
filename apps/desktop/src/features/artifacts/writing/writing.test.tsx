// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  fireEvent,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useContext } from "react";
import type { ArtifactAttempt } from "@/lib/api/artifact-attempts";
import type { ArtifactView } from "@/lib/api/artifacts";
import { deferred } from "@/lib/workspace-reads/test-support";
import { renderWithReads } from "@/test/render-with-reads";
import { ProposalContext } from "../design/canvas/proposal";
import { DesignBoard } from "../design/canvas/DesignBoard";
import type { FrameState } from "../design/design-model";
import { VersionHistory } from "../history/VersionHistory";
import { AttemptStage } from "./AttemptStage";
import { librarySections } from "./library-sections";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  clearMocks();
});

const attempt: ArtifactAttempt = {
  id: "attempt",
  artifact_id: "a",
  title: "Checkout flow",
  artifact_type: "design",
  number: 4,
  starting_version_id: "v3",
  state: "unfinished",
  reason: "save_failed",
  error: "disk full",
  error_code: "disk_full",
  note: null,
  agent: "Designer",
  chat_id: null,
  started_at: "2026-12-01T10:00:00Z",
  last_activity_at: "2026-12-01T10:05:00Z",
  planned: 12,
  done: 8,
  unit: null,
  missing: [],
  version_id: null,
};

const view = {
  id: "a",
  title: "Checkout flow",
  current_version_id: "v3",
  current_number: 3,
  version_id: "v3",
  next_number: 4,
  files: [],
} as unknown as ArtifactView;

const actions = {
  onOpenCurrent: () => {},
  onKeep: () => {},
  onSaved: () => {},
  onDiscarded: () => {},
  onOpenChat: () => {},
};

/** A version that could not be saved, in the viewer's place. */
function notSaved() {
  const asked: string[] = [];
  mockIPC((command) => {
    asked.push(command);
    return command === "artifact_attempt"
      ? {
          ...attempt,
          parts: [],
          files: [],
          design: null,
          chat: null,
        }
      : null;
  });
  renderWithReads(
    <AttemptStage attempt={attempt} view={view} {...actions}>
      <p>Current</p>
    </AttemptStage>,
  );
  return asked;
}

describe("a Design while it is written", () => {
  // jsdom has no layout, and the places are drawn once the canvas has a size.
  beforeEach(() => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    );
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(1000);
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(700);
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("keeps every screen's place when one arrives", () => {
    const at = (hash: string) => ({ file: "index.html", query: "", hash });
    const design = {
      screens: ["Bag", "Payment", "Receipt"].map((title) => ({
        id: title,
        title,
        width: 340,
        height: 648,
        destination: at(title),
        page: "",
        position: null,
      })),
      states: [],
      flows: [],
      pages: [],
      sections: [],
      notes: [],
      controls: [],
      omitted: [],
    };
    const board = (states: Record<string, FrameState>) => (
      <DesignBoard
        design={design}
        session={null}
        pictures={null}
        frameStateOf={(id) => states[id] ?? "planned"}
        incomplete
      />
    );
    const places = () =>
      [...document.querySelectorAll<HTMLElement>(".react-flow__node")].map(
        (node) => [
          node.textContent.match(/Bag|Payment|Receipt/)?.[0],
          node.style.transform,
        ],
      );
    const { rerender } = renderWithReads(board({ Bag: "writing" }));
    const before = places();
    expect(before.map(([name]) => name)).toEqual(["Bag", "Payment", "Receipt"]);
    rerender(board({ Bag: "missing", Payment: "writing" }));
    expect(places()).toEqual(before);
  });
});

/** A New Design of six screens, all of them written, and what was asked of it. */
function sixWritten() {
  const ids = ["s0", "s1", "s2", "s3", "s4", "s5"];
  const list = ids.map((id) => ({
    id,
    title: `Screen ${id}`,
    width: 340,
    height: 648,
    destination: { file: `${id}.html`, query: "", hash: "" },
  }));
  const drawn: string[] = [];
  const secret = "a".repeat(64);
  mockIPC((command, args) => {
    if (command === "artifact_attempt")
      return {
        ...attempt,
        state: "writing",
        reason: null,
        error: null,
        parts: list.map((screen) => ({
          screen,
          delivered: true,
          files: [screen.destination.file],
        })),
        files: ids.map((id) => ({
          name: `${id}.html`,
          role: "page",
          primary: id === "s0",
          file_id: id,
          filename: `${id}.html`,
          size_bytes: 1,
          locator: `${id}/${id}.html`,
          target: null,
          missing: null,
        })),
        design: { screens: list, states: [], flows: [] },
        chat: null,
      };
    if (command === "open_artifact_attempt_preview")
      return {
        url: `http://127.0.0.1:4000/p/${secret}/s0.html`,
        origin: "http://127.0.0.1:4000",
        token: secret,
        nonce: secret,
        linkNonce: secret,
        pages: ids.map((id) => `${id}.html`),
      };
    if (command === "design_draft_picture") {
      drawn.push((args as { screen: string }).screen);
      return { status: "ready", url: "data:image/png;base64,AAAA" };
    }
    return null;
  });
  return drawn;
}

describe("the pages of unfinished work", () => {
  beforeEach(() => {
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(1000);
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(700);
  });
  afterEach(() => vi.restoreAllMocks());

  it("runs at most four and shows a picture of every screen", async () => {
    const drawn = sixWritten();
    renderWithReads(
      <AttemptStage attempt={attempt} view={null} {...actions} />,
    );
    await waitFor(() =>
      expect(document.querySelectorAll("[data-screen] img")).toHaveLength(6),
    );
    await waitFor(() =>
      expect(document.querySelectorAll("iframe.design-page")).toHaveLength(4),
    );
    expect(new Set(drawn)).toEqual(
      new Set(["s0", "s1", "s2", "s3", "s4", "s5"]),
    );

    fireEvent.click(screen.getByRole("button", { name: "Play" }));
    const player = await screen.findByRole("dialog", { name: "Play" });
    const page = player.querySelector("iframe");
    expect(page).toHaveProperty("isConnected", true);
    fireEvent.load(page!);
    await waitFor(() =>
      expect(player.querySelector(".design-play-cover img")).toHaveProperty(
        "isConnected",
        true,
      ),
    );
  });
});

describe("a Design that was stopped", () => {
  beforeEach(() => {
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(1000);
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(700);
  });
  afterEach(() => vi.restoreAllMocks());

  it("says Not written only for screens the version before did not have", async () => {
    const screenNamed = (title: string) => ({
      id: title,
      title,
      width: 340,
      height: 648,
      destination: { file: `${title}.html`, query: "", hash: "" },
    });
    const list = (names: string[]) => ({
      screens: names.map(screenNamed),
      states: [],
      flows: [],
    });
    mockIPC((command) => {
      if (command === "artifact_attempt")
        return {
          ...attempt,
          reason: "stopped",
          parts: [],
          files: [],
          design: list(["Bag", "Payment", "Receipt"]),
          chat: null,
        };
      if (command === "artifact_design")
        return { status: "ready", design: list(["Bag", "Payment"]) };
      return null;
    });
    renderWithReads(
      <AttemptStage attempt={attempt} view={view} {...actions}>
        <p>Current</p>
      </AttemptStage>,
    );
    // Each is said once more, hidden, to a screen reader: count what is drawn.
    const drawn = { selector: ".design-screen-words" };
    await waitFor(() =>
      expect(screen.getAllByText("Not changed", drawn)).toHaveLength(2),
    );
    expect(screen.getAllByText("Not written", drawn)).toHaveLength(1);
  });
});

describe("a version that wasn’t saved", () => {
  it("says what is safe after a full disk and saves again", async () => {
    const asked = notSaved();
    await screen.findByText(
      "The disk is full. Free some space, then save again. The 8 finished screens are safe, and v3 is still in use.",
    );
    fireEvent.click(screen.getByRole("button", { name: "Save again" }));
    await waitFor(() => expect(asked).toContain("retry_artifact_attempt"));
  });

  it("asks before it discards", async () => {
    const asked = notSaved();
    fireEvent.click(await screen.findByRole("button", { name: "Discard v4" }));
    const dialog = await screen.findByRole("dialog");
    expect(asked).not.toContain("discard_artifact_attempt");
    fireEvent.click(
      [...dialog.querySelectorAll("button")].find((button) =>
        button.textContent.startsWith("Discard v4"),
      )!,
    );
    await waitFor(() => expect(asked).toContain("discard_artifact_attempt"));
  });
});

describe("a Design overtaken by a newer version", () => {
  beforeEach(() => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    );
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(1000);
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(700);
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  const design = {
    screens: [
      {
        id: "pay",
        title: "Payment",
        width: 390,
        height: 844,
        destination: { file: "pay.html", query: "", hash: "" },
        page: "",
        position: null,
      },
    ],
    states: [],
    flows: [],
    pages: [],
    sections: [],
    notes: [],
    controls: [],
    omitted: [],
  };
  /** Stands for the viewer of the current version: its field and what floats on it. */
  function Viewer() {
    const proposal = useContext(ProposalContext);
    return (
      <>
        {proposal?.over}
        <textarea aria-label="Ask" />
        {proposal?.shown && <p>What would be saved</p>}
        {proposal?.shown?.session && (
          <button onClick={() => proposal.shown?.onDisplay?.(true)}>
            Candidate preview ready
          </button>
        )}
      </>
    );
  }
  const combined = (chosen: "yours" | "theirs" | null, subject = "text") => ({
    current_version_id: "v4",
    current_number: 4,
    current_agent: "Mira",
    starting_number: 3,
    candidate: chosen ?? "open",
    choices: [
      {
        id: "button",
        screens: ["pay"],
        title: "Payment",
        subject,
        yours: "Pay $76",
        theirs: "Place order",
        can_yours: true,
        can_theirs: true,
        chosen,
      },
    ],
    removed: [],
    design,
    whole: {},
  });

  it("shows a version's picture for a screen it has as it is, and runs only a joined one", async () => {
    const screenNamed = (id: string) => ({
      ...design.screens[0]!,
      id,
      title: id,
      destination: { file: `${id}.html`, query: "", hash: "" },
    });
    const three = {
      ...design,
      screens: ["pay", "bag", "done"].map(screenNamed),
    };
    const asked: string[] = [];
    const secret = "a".repeat(64);
    mockIPC((command, args) => {
      const sent = args as { screen?: string; versionId?: string };
      if (command === "artifact_attempt")
        return { ...attempt, parts: [], files: [], design: three, chat: null };
      if (command === "combine_artifact_attempt")
        return {
          ...combined("yours"),
          design: three,
          whole: { bag: "theirs", done: "yours" },
        };
      if (command === "open_artifact_combined_preview")
        return {
          url: `http://127.0.0.1:4000/p/${secret}/pay.html`,
          origin: "http://127.0.0.1:4000",
          token: secret,
          nonce: secret,
          linkNonce: secret,
          pages: ["pay.html", "bag.html", "done.html"],
        };
      if (command === "design_picture" || command === "design_draft_picture") {
        asked.push(`${command} ${sent.screen} ${sent.versionId ?? ""}`.trim());
        return { status: "ready", url: "data:image/png;base64,AAAA" };
      }
      if (command === "artifact_design") return { status: "none" };
      return null;
    });
    /** Stands for the viewer of the current version, on the canvas it proposes. */
    function Canvas() {
      const proposal = useContext(ProposalContext);
      const shown = proposal?.shown;
      return shown ? (
        <DesignBoard
          design={shown.design}
          session={shown.session}
          pictures={null}
          pictureOf={shown.pictureOf}
          frameStateOf={() => (shown.session ? "ready" : "loading")}
          incomplete={!shown.session}
        />
      ) : (
        <>{proposal?.over}</>
      );
    }
    renderWithReads(
      <AttemptStage
        attempt={attempt}
        view={{ ...view, current_version_id: "v4", current_number: 4 }}
        {...actions}
      >
        <Canvas />
      </AttemptStage>,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "Apply to current" }),
    );
    await waitFor(() =>
      expect(document.querySelectorAll("iframe.design-page")).toHaveLength(1),
    );
    expect(
      document.querySelector('[data-screen="pay"] iframe.design-page'),
    ).not.toBeNull();
    await waitFor(() =>
      expect(new Set(asked)).toEqual(
        // The joined and unfinished pages keep their saved covers until
        // their own previews are ready. Only pay needs a live page.
        new Set([
          "design_picture bag v4",
          "design_draft_picture done",
          "design_picture pay v4",
          "design_picture done v4",
        ]),
      ),
    );
  });

  it("saves only after every overlap is chosen and the chosen preview is ready", async () => {
    let finished: unknown;
    const onSaved = vi.fn();
    const preview = (token: string) => ({
      url: `http://127.0.0.1:4000/p/${token}/pay.html`,
      origin: "http://127.0.0.1:4000",
      token,
      nonce: token,
      linkNonce: token,
      pages: ["pay.html"],
    });
    const chosenPreview = deferred<ReturnType<typeof preview>>();
    const previews: unknown[] = [];
    mockIPC((command, args) => {
      const sent = args as {
        decisions?: Record<string, "yours" | "theirs">;
      };
      if (command === "artifact_attempt")
        return { ...attempt, parts: [], files: [], design, chat: null };
      if (command === "combine_artifact_attempt")
        return combined(sent.decisions?.button ?? null);
      if (command === "open_artifact_combined_preview") {
        previews.push(args);
        return previews.length === 1
          ? preview("a".repeat(64))
          : chosenPreview.promise;
      }
      if (command === "finish_artifact_attempt") {
        finished = args;
        return { status: "saved", artifact_id: "a", version_id: "v5" };
      }
      if (command === "artifact_design") return { status: "none" };
      return null;
    });
    renderWithReads(
      <AttemptStage
        attempt={attempt}
        view={{ ...view, current_version_id: "v4", current_number: 4 }}
        {...actions}
        onSaved={onSaved}
      >
        <Viewer />
      </AttemptStage>,
    );

    await screen.findByText(
      "Mira saved v4 while Designer worked from v3. Both versions are safe.",
    );
    // The field stays under the notice and under what would be saved.
    screen.getByRole("textbox", { name: "Ask" });
    fireEvent.click(screen.getByRole("button", { name: "Apply to current" }));
    await screen.findByText("Candidate preview ready");
    screen.getByRole("textbox", { name: "Ask" });
    const save = await screen.findByRole("button", { name: "Save version" });
    // Words are their two rows, without pictures.
    expect(screen.queryByRole("figure")).toBeNull();
    expect((save as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("radio", { name: /Pay \$76/ }));
    await waitFor(() =>
      expect(previews).toEqual([
        expect.objectContaining({ attemptId: "attempt", candidate: "open" }),
        expect.objectContaining({ attemptId: "attempt", candidate: "yours" }),
      ]),
    );
    expect((save as HTMLButtonElement).disabled).toBe(true);
    expect(screen.queryByText("Candidate preview ready")).toBeNull();
    expect(finished).toBeUndefined();

    await act(async () => chosenPreview.resolve(preview("b".repeat(64))));
    const page = await screen.findByText("Candidate preview ready");
    expect((save as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(page);
    await waitFor(() =>
      expect(
        (
          screen.getByRole("button", {
            name: "Save version",
          }) as HTMLButtonElement
        ).disabled,
      ).toBe(false),
    );
    fireEvent.click(screen.getByRole("button", { name: "Save version" }));

    await waitFor(() => expect(onSaved).toHaveBeenCalledWith("a", "v5"));
    expect(finished).toMatchObject({
      id: "attempt",
      choice: {
        kind: "combined",
        version_id: "v4",
        candidate: "yours",
        decisions: { button: "yours" },
      },
    });
  });

  it("names the pictures of what is not words as its rows do", async () => {
    mockIPC((command) => {
      if (command === "artifact_attempt")
        return { ...attempt, parts: [], files: [], design, chat: null };
      if (command === "combine_artifact_attempt")
        return combined(null, "style");
      if (command === "artifact_design") return { status: "none" };
      return null;
    });
    renderWithReads(
      <AttemptStage
        attempt={attempt}
        view={{ ...view, current_version_id: "v4", current_number: 4 }}
        {...actions}
      >
        <Viewer />
      </AttemptStage>,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "Apply to current" }),
    );
    await screen.findByRole("button", { name: "Save version" });
    expect(
      screen
        .getAllByRole("figure")
        .map((each) => each.querySelector("figcaption")?.textContent),
    ).toEqual(["v4", "Designer"]);
  });
});

describe("the library", () => {
  const now = Date.parse("2026-12-01T12:00:00Z");
  const created = (id: string, change: Partial<ArtifactAttempt>) => ({
    attempt: { ...attempt, id, artifact_id: null, ...change },
    entry: null,
  });
  const read = {
    entries: [
      ["yesterday", "2026-11-30T11:00:00Z"],
      ["days", "2026-11-28T11:00:00Z"],
      ["weeks", "2026-11-10T11:00:00Z"],
    ].map(([id, changed_at]) => ({
      id,
      changed_at,
      projects: [],
    })) as unknown as Parameters<typeof librarySections>[0]["entries"],
    attempts: [
      created("w", { state: "writing", reason: null }),
      created("s", {}),
      created("u", { reason: "stopped" }),
    ],
    byProject: false,
    more: true,
    now,
  };

  it("starts a long library with what is being written and not saved, and counts what is loaded", () => {
    expect(
      librarySections({ ...read, total: 200 }).map(({ name, count }) => [
        name,
        count,
      ]),
    ).toEqual([
      ["Being written", 1],
      ["Not saved", 1],
      ["Today", 1],
      ["Yesterday", 1],
      ["This week", 1],
      ["Earlier", undefined],
    ]);
  });

  it("leaves them among the others in a short library", () => {
    expect(
      librarySections({ ...read, more: false, total: 6 }).map((section) => [
        section.name,
        section.count,
        section.rows.length,
      ]),
    ).toEqual([
      ["Today", undefined, 3],
      ["Earlier", undefined, 3],
    ]);
  });
});

describe("version history", () => {
  it("offers neither Approve nor Restore for a version not finished", async () => {
    const version = (number: number) => ({
      id: `v${number}`,
      number,
      current: number === 3,
      saved_at: "2026-12-01T09:00:00Z",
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
    mockIPC((command) =>
      command === "artifact_versions" ? [version(3), version(2)] : null,
    );
    const history = (shownAttempt: string | null) => (
      <VersionHistory
        view={view}
        attempts={[{ ...attempt, reason: "stopped" }]}
        shownAttempt={shownAttempt}
        onAttempt={() => {}}
        missingFiles={{
          trying: false,
          failure: null,
          removed: false,
          retry: () => {},
        }}
        onVersion={() => {}}
        onSend={() => {}}
        onDialog={() => {}}
        narrow={false}
        onClose={() => {}}
      />
    );
    const { rerender } = renderWithReads(history(null));
    await screen.findByText("Not finished");
    await screen.findByRole("button", { name: /^Approve v3/ });
    rerender(history("attempt"));
    expect(screen.queryByRole("button", { name: /^Approve v/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Restore v/ })).toBeNull();
  });
});
