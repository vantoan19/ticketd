// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, test, vi } from "vitest";
import type { AgentRequest } from "@/lib/api/agent-requests";
import type { ArtifactView } from "@/lib/api/artifacts";
import { changes, type ChangeRequest } from "@/lib/api/discussion-changes";
import type {
  Discussion,
  DiscussionEntry,
  DiscussionOutcome,
} from "@/lib/api/discussions";
import { ArtifactThread } from "./ArtifactThread";

const request = {
  id: "r1",
  agent_id: "designer",
  agent_name: "Designer",
  answer_entry_id: "answer",
  state: "answered",
} as AgentRequest;
const entry = { id: "answer", body: "Updated it." } as DiscussionEntry;

// The thread's own parts have their tests; this one is what is added to it.
vi.mock("@/features/discussions/Thread", () => ({
  Thread: ({
    replies,
  }: {
    replies: (
      entry: DiscussionEntry | null,
      requests: AgentRequest[],
    ) => React.ReactNode;
  }) => (
    <>
      {replies(entry, [request])}
      {replies(null, [request])}
    </>
  ),
}));
vi.mock("@/lib/api/discussion-changes", () => ({
  changes: { list: vi.fn() },
}));

const change = (check: ChangeRequest["check"]) =>
  ({
    request,
    target: { kind: "artifact", id: "a1", version_id: "v3" },
    check,
  }) as ChangeRequest;
const outcome = (revision: string | null) =>
  ({
    id: "r1",
    kind: "artifact",
    target_id: "a1",
    revision,
    target: { reference: "v4", title: "Checkout flow", trashed: false },
  }) as DiscussionOutcome;

function show(found: ChangeRequest[], outcomes: DiscussionOutcome[] = []) {
  vi.mocked(changes.list).mockResolvedValue(found);
  const onOpenVersion = vi.fn();
  const onReviewDraft = vi.fn();
  render(
    <ArtifactThread
      view={{ artifact_type: "design" } as ArtifactView}
      onOpenVersion={onOpenVersion}
      onReviewDraft={onReviewDraft}
      discussion={{ id: "d1", resolved_at: null, outcomes } as Discussion}
      chrome={{} as never}
      readOnly={false}
      selection={null}
      quote={{ label: "Checkout flow" }}
      reloadKey=""
      write={async () => true}
      onResolved={() => {}}
      onSaved={() => {}}
    />,
  );
  return { onOpenVersion, onReviewDraft };
}

afterEach(cleanup);

const askButton = () =>
  screen.queryByRole("button", { name: "Request revision…" });

describe("a revision in the thread", () => {
  test("a reply alone offers the request and claims nothing", async () => {
    show([]);

    expect(await screen.findByRole("button")).toBe(askButton());
    expect(screen.queryByText("No new version was created.")).toBeNull();
  });

  test("the saved version is a card that opens it", async () => {
    const user = userEvent.setup();
    const { onOpenVersion } = show(
      [
        change({
          state: "artifact_saved",
          artifact_id: "a1",
          version_id: "v4",
          number: 4,
        }),
      ],
      [outcome("v4")],
    );
    await user.click(
      await screen.findByRole("button", { name: "Checkout flow · v4" }),
    );

    expect(onOpenVersion).toHaveBeenCalledWith("a1", "v4");
    expect(askButton()).toBeNull();
  });

  test("an identical save says no version was created", async () => {
    show([change({ state: "artifact_unchanged" })], [outcome(null)]);

    expect(await screen.findByText("No new version was created.")).toBeTruthy();
  });

  test("a draft a newer version overtook waits to be reviewed", async () => {
    const user = userEvent.setup();
    const { onReviewDraft } = show([
      change({ state: "artifact_stale", draft_version_id: "draft" }),
    ]);
    await user.click(
      await screen.findByRole("button", { name: "Review draft" }),
    );

    expect(onReviewDraft).toHaveBeenCalledWith("draft");
  });
});
