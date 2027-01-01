// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ArtifactVersionSummary, ArtifactView } from "@/lib/api/artifacts";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ArtifactsPage } from "../../ArtifactsPage";
import { freshArtifactsPlace } from "../../artifacts-place";
import { lastDesignPlace } from "../../last-place";
import { ArtifactTabStage } from "../../chat/ArtifactTabStage";
import { artifactView } from "../../organize/test-fixtures";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

/** A window of 1000 by 800 where every move is made at once. */
function room() {
  for (const side of ["clientWidth", "clientHeight"] as const)
    vi.spyOn(HTMLElement.prototype, side, "get").mockReturnValue(
      side === "clientWidth" ? 1000 : 800,
    );
  const media = window.matchMedia.bind(window);
  vi.spyOn(window, "matchMedia").mockImplementation((query) => ({
    ...media(query),
    matches: query.includes("reduced-motion"),
  }));
}

beforeEach(() => {
  // Each test opens the Design anew, not where the last one left it.
  localStorage.clear();
  room();
});
afterEach(() => {
  cleanup();
  clearMocks();
  vi.restoreAllMocks();
});

const notes = ["First screens", "Added the declined card", "Bigger Pay button"];
const makers = ["Codex", "Claude Code", "Codex"];
const summary = (number: number): ArtifactVersionSummary => ({
  id: `v${number}`,
  number,
  current: number === 3,
  saved_at: `2026-12-2${number}T10:00:00Z`,
  saved_by: makers[number - 1]!,
  device: null,
  note: notes[number - 1]!,
  restored_from: null,
  approvals: [],
  removed: false,
  contender: false,
  shared_base: false,
  draft_base: null,
  passed_over: [],
});

const view = (version: string | null | undefined): ArtifactView => ({
  ...artifactView,
  artifact_type: "design",
  title: "Checkout",
  archived: false,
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
      missing: null,
      removed: false,
    },
  ],
  current_version_id: "v3",
  current_number: 3,
  next_number: 4,
  version_id: version ?? "v3",
  number: Number((version ?? "v3").slice(1)),
});

const at_ = (hash: string) => ({ file: "index.html", query: "", hash });
/** The declined card came with v3. */
const design = (version: string) => ({
  screens: ["Bag", "Payment", ...(version === "v3" ? ["Declined"] : [])].map(
    (title) => ({
      id: title,
      title,
      width: 340,
      height: 648,
      destination: at_(title),
    }),
  ),
  states: [],
  flows: [],
});
const secret = "a".repeat(64);

type Call = { command: string; args: Record<string, unknown> };

function backend(
  answer: (call: Call) => unknown | undefined = () => undefined,
) {
  const calls: Call[] = [];
  mockIPC((command, args) => {
    const call = { command, args: (args ?? {}) as Record<string, unknown> };
    calls.push(call);
    const own = answer(call);
    if (own !== undefined) return own;
    const version = call.args.versionId as string | null | undefined;
    if (command === "artifact_open") return view(version);
    if (command === "artifact_versions") return [3, 2, 1].map(summary);
    if (command === "artifact_design")
      return { status: "ready", design: design(version!) };
    if (command === "open_artifact_preview")
      return {
        url: `http://127.0.0.1:4000/p/${secret}/index.html`,
        origin: "http://127.0.0.1:4000",
        token: secret,
        nonce: secret,
        linkNonce: secret,
        pages: ["index.html"],
      };
    if (command === "design_picture")
      return { status: "ready", url: "data:image/png;base64,AAAA" };
    if (command === "artifact_library") return { entries: [], total: 0 };
    if (command === "artifact_cleanup")
      return { artifact_id: artifactView.id, versions: [] };
    return command.startsWith("plugin:") ? null : [];
  });
  return {
    calls,
    of: (command: string) =>
      calls.filter((call) => call.command === command).map((call) => call.args),
  };
}

function page() {
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ArtifactsPage
        places={{
          recall: <T,>() =>
            ({
              ...freshArtifactsPlace,
              open: { id: artifactView.id, version: null },
              expanded: true,
            }) as T,
          remember: () => {},
        }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );
}

const canvas = () => document.querySelector<HTMLElement>(".design-canvas")!;
const openScreens = () =>
  [...document.querySelectorAll("[data-screen][data-here]")].map((each) =>
    each.getAttribute("data-screen"),
  );
const openLine = async () => {
  await screen.findByRole("button", { name: "Bag" });
  fireEvent.click(screen.getByRole("button", { name: "Version 3" }));
  return screen.findByRole("slider", { name: "Version" });
};
const said = () =>
  screen
    .getByRole("slider", { name: "Version" })
    .getAttribute("aria-valuetext");
const press = (key: string) =>
  fireEvent.keyDown(screen.getByRole("slider", { name: "Version" }), { key });
/** Waits until the canvas shows this version, and its actions with it. */
const arrived = (button: string) =>
  waitFor(() =>
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: button }).disabled,
    ).toBe(false),
  );

describe("the time line of a Design", () => {
  it("opens from the version in the path and walks the versions on the same canvas", async () => {
    backend();
    page();
    await openLine();
    expect(said()).toBe("Version 3, Bigger Pay button, Codex");
    screen.getByRole("button", { name: "Approve v3" });
    const [shown, zoom] = [canvas(), canvas().dataset.zoom];

    press("ArrowLeft");
    expect(said()).toBe("Version 2, Added the declined card, Claude Code");
    await arrived("Restore v2");
    screen.getByText("Added the declined card");
    screen.getByRole("button", { name: "Version 2" });
    screen.getByText("You are looking at v2. Press Escape to go back to v3.");
    expect(screen.queryByText("Earlier version · v2")).toBeNull();
    expect(canvas()).toBe(shown);
    expect(canvas().dataset.zoom).toBe(zoom);

    press("Home");
    await arrived("Restore v1");
    press("End");
    await arrived("Approve v3");

    press("ArrowLeft");
    await arrived("Restore v2");
    press("Escape");
    await screen.findByRole("button", { name: "Version 3" });
    expect(screen.queryByRole("slider")).toBeNull();
  });

  it("takes no comments on an earlier version", async () => {
    backend();
    page();
    await openLine();
    // Comments are offered once the discussion knows the screens' File.
    const offered = async () => {
      fireEvent.keyDown(screen.getByRole("button", { name: "More for Bag" }), {
        key: "Enter",
      });
      const menu = await screen.findByRole("menu");
      const items = within(menu)
        .getAllByRole("menuitem")
        .map((item) => item.textContent);
      fireEvent.keyDown(menu, { key: "Escape" });
      await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
      return items;
    };
    await waitFor(async () => expect(await offered()).toContain("Comment"));
    press("ArrowLeft");
    await arrived("Restore v2");
    expect(await offered()).not.toContain("Comment");
    press("End");
    await arrived("Approve v3");
    // Standing at a screen whose page runs, its parts can be picked.
    fireEvent.click(screen.getByRole("button", { name: "Bag" }));
    await waitFor(() =>
      expect(document.querySelector("iframe.design-page")).not.toBeNull(),
    );
    press("ArrowLeft");
    await arrived("Restore v2");
    expect(openScreens()).toEqual(["Bag"]);
  });

  it("says in the Discussion which version you see, and leads back", async () => {
    backend();
    page();
    await openLine();
    press("ArrowLeft");
    await arrived("Restore v2");
    fireEvent.click(screen.getByRole("button", { name: /^Discussion/ }));
    await screen.findByText("You are looking at v2.");
    fireEvent.click(screen.getByRole("button", { name: "Back to v3" }));
    await screen.findByRole("button", { name: "Version 3" });
    await waitFor(() =>
      expect(screen.queryByText("You are looking at v2.")).toBeNull(),
    );
  });

  /** The version the stored place names, which a Design opens on again. */
  const left = () => lastDesignPlace(artifactView.id)?.version;
  /** Long enough for the place to be read again, were it read again. */
  const settle = () => new Promise((done) => setTimeout(done, 300));

  it.each([
    ["End", () => press("End")],
    ["Escape", () => press("Escape")],
    [
      "Back to v3",
      async () => {
        fireEvent.click(screen.getByRole("button", { name: /^Discussion/ }));
        fireEvent.click(
          await screen.findByRole("button", { name: "Back to v3" }),
        );
      },
    ],
  ])("stays on the newest version chosen by %s", async (_, choose) => {
    backend();
    page();
    await openLine();
    press("ArrowLeft");
    await arrived("Restore v2");
    fireEvent.click(screen.getByRole("button", { name: "Bag" }));
    await waitFor(() => expect(left()).toBe("v2"));

    await choose();

    await waitFor(() => expect(left()).toBe("v3"));
    // The old version's actions stand until the newest one is on the canvas.
    const old = () => screen.queryByRole("button", { name: "Restore v2" });
    await waitFor(() => expect(old()).toBeNull());
    await settle();
    expect(left()).toBe("v3");
    expect(old()).toBeNull();
  });

  it("opens again on the version it was left on", async () => {
    backend();
    page();
    await openLine();
    press("ArrowLeft");
    await arrived("Restore v2");
    await waitFor(() => expect(left()).toBe("v2"));

    cleanup();
    page();

    await screen.findByRole("button", { name: "Version 2" });
    // Back on the newest one, and left there without a move. On an earlier
    // version the line is open by itself.
    await screen.findByRole("slider", { name: "Version" });
    press("End");
    // There the line, which nobody asked for, closes again.
    await screen.findByRole("button", { name: "Version 3" });
    await waitFor(() => expect(left()).toBe("v3"));
    cleanup();
    page();
    await screen.findByRole("button", { name: "Version 3" });
    await settle();
    screen.getByRole("button", { name: "Version 3" });
  });

  it("shows all screens where a version lacks the open one, and opens it again", async () => {
    backend();
    page();
    await openLine();
    fireEvent.click(screen.getByRole("button", { name: "Declined" }));
    expect(openScreens()).toEqual(["Declined"]);
    const zoom = canvas().dataset.zoom;

    press("ArrowLeft");
    await arrived("Restore v2");
    expect(screen.queryByRole("button", { name: "Declined" })).toBeNull();
    expect(openScreens()).toEqual([]);
    expect(canvas().dataset.zoom).toBe(zoom);

    press("ArrowRight");
    await arrived("Approve v3");
    await waitFor(() => expect(openScreens()).toEqual(["Declined"]));
    expect(canvas().dataset.zoom).toBe(zoom);
  });

  it("loads pictures and pages only for the version where you stop", async () => {
    const desk = backend();
    page();
    await openLine();
    await waitFor(() =>
      expect(desk.of("open_artifact_preview")).toHaveLength(1),
    );
    press("ArrowLeft");
    press("ArrowLeft");
    await arrived("Restore v1");
    await waitFor(() =>
      expect(desk.of("open_artifact_preview").map((a) => a.versionId)).toEqual([
        "v3",
        "v1",
      ]),
    );
    expect(
      desk
        .of("design_picture")
        .filter((args) => args.versionId === "v2" && !args.stored),
    ).toEqual([]);
  });

  it("keeps the newer choice when an earlier read arrives late", async () => {
    let answer: (status: unknown) => void = () => {};
    backend(({ command, args }) =>
      command === "artifact_design" && args.versionId === "v2"
        ? new Promise((resolve) => (answer = resolve))
        : undefined,
    );
    page();
    await openLine();
    press("ArrowLeft");
    await waitFor(() =>
      expect(
        screen.queryByRole("button", { name: "Restore v2" }),
      ).not.toBeNull(),
    );
    press("End");
    await arrived("Approve v3");
    answer({ status: "ready", design: design("v2") });
    await new Promise((resolve) => setTimeout(resolve, 20));
    screen.getByRole("button", { name: "Declined" });
  });

  it("approves exactly the version you see", async () => {
    const desk = backend(({ command }) =>
      command === "artifact_approve" ? view(null) : undefined,
    );
    page();
    await openLine();
    fireEvent.click(screen.getByRole("button", { name: "Approve v3" }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Approve v3" }));
    await waitFor(() =>
      expect(desk.of("artifact_approve")).toMatchObject([{ versionId: "v3" }]),
    );
  });

  it("restores against the version that was current, and says when it was not", async () => {
    const desk = backend(({ command }) => {
      if (command === "artifact_restore")
        throw { message: "Somebody saved in between. Nothing was restored." };
      return undefined;
    });
    page();
    await openLine();
    press("ArrowLeft");
    await arrived("Restore v2");
    fireEvent.click(screen.getByRole("button", { name: "Restore v2" }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Restore as v4" }),
    );
    await within(dialog).findByRole("alert");
    expect(desk.of("artifact_restore")).toMatchObject([
      { versionId: "v2", expectedVersionId: "v3" },
    ]);
  });

  it("says what a cleaned-up version is missing and offers nothing on it", async () => {
    backend(({ command }) =>
      command === "artifact_versions"
        ? [summary(3), { ...summary(2), removed: true }, summary(1)]
        : undefined,
    );
    page();
    await openLine();
    press("ArrowLeft");
    await screen.findByText("Removed by cleanup");
    expect(screen.queryByRole("button", { name: "Restore v2" })).toBeNull();
  });

  it("asks which of two versions from two computers to continue with", async () => {
    backend(({ command, args }) => {
      const fork = {
        unresolved: true,
        current_version_id: "v3",
        current_number: 3,
      };
      if (command === "artifact_open")
        return { ...view(args.versionId as string | null), ...fork };
      if (command === "artifact_versions")
        return [
          { ...summary(3), contender: true },
          { ...summary(2), number: 3, id: "v2", contender: true },
          { ...summary(1), shared_base: true },
        ];
      return undefined;
    });
    page();
    await screen.findByRole("button", { name: "Bag" });
    fireEvent.click(screen.getByRole("button", { name: /handoffs/ }));
    await screen.findByRole("slider", { name: "Version" });
    fireEvent.click(screen.getByRole("button", { name: "Continue with v3" }));
    await screen.findByRole("dialog", { name: /Continue with/ });
  });

  it("keeps the way back on the time line when Discussion covers a Chat tab", async () => {
    backend();
    const onVersion = vi.fn();
    render(
      <TestReads signal={fakeChangeSignal()}>
        <ArtifactTabStage
          id={artifactView.id}
          version="v2"
          active
          onVersion={onVersion}
        />
      </TestReads>,
    );
    await screen.findByRole("slider", { name: "Version" });
    fireEvent.click(screen.getByRole("button", { name: /^Discussion/ }));
    const close = await screen.findByRole("button", {
      name: "Close Discussion",
    });
    expect(screen.queryByText("You are looking at v2.")).toBeNull();
    fireEvent.keyDown(close, { key: "Escape" });
    await screen.findByRole("button", { name: "Back to v3 (Esc)" });
    press("Escape");
    expect(onVersion).toHaveBeenCalledWith(null);
  });

  it("opens beside a Chat too", async () => {
    backend();
    const onVersion = vi.fn();
    render(
      <TestReads signal={fakeChangeSignal()}>
        <ArtifactTabStage id={artifactView.id} active onVersion={onVersion} />
      </TestReads>,
    );
    await openLine();
    press("ArrowLeft");
    expect(onVersion).toHaveBeenCalledWith("v2");
  });
});
