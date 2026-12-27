// @vitest-environment jsdom
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { GithubReadinessSnapshot } from "@/lib/api/github";
import { deferred } from "@/lib/workspace-reads/test-support";
import {
  createGithubChecksStore,
  resetGithubChecks,
  useGithubChecks,
} from "./github-checks";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

beforeEach(() => {
  resetGithubChecks();
  bridge.invoke.mockReset();
});

afterEach(() => {
  cleanup();
});

const connected: GithubReadinessSnapshot = {
  hosts: [
    { host: "github.com", state: "connected", login: "octo", message: null },
  ],
  migration_notices: [
    { repository: "github.com/acme/web", message: "Review filters" },
  ],
};

test("github checks store keeps last hosts and migration notices on a failed re-check and forces on retry", async () => {
  const pendingFirst = deferred<GithubReadinessSnapshot>();
  const read = vi.fn<(force: boolean) => Promise<GithubReadinessSnapshot>>();
  read.mockReturnValueOnce(pendingFirst.promise);
  const store = createGithubChecksStore(read);

  expect(store.getSnapshot().phase).toBe("idle");
  const p1 = store.refresh(false);
  const p2 = store.refresh(false);
  expect(read).toHaveBeenCalledTimes(1);
  expect(read).toHaveBeenCalledWith(false);
  expect(store.getSnapshot().phase).toBe("loading");
  expect(store.getSnapshot().checking).toBe(true);

  pendingFirst.resolve(connected);
  await expect(Promise.all([p1, p2])).resolves.toEqual([true, true]);
  expect(store.getSnapshot()).toEqual({
    phase: "done",
    hosts: connected.hosts,
    migration_notices: connected.migration_notices,
    checking: false,
  });

  read.mockRejectedValueOnce(new Error("gh probe timed out"));
  await expect(store.refresh(true)).resolves.toBe(false);
  expect(read).toHaveBeenLastCalledWith(true);
  const failed = store.getSnapshot();
  expect(failed.phase).toBe("failed");
  expect(failed.checking).toBe(false);
  expect(failed.hosts).toEqual(connected.hosts);
  expect(failed.migration_notices).toEqual(connected.migration_notices);
  if (failed.phase !== "failed") throw new Error("expected failed phase");
  expect(failed.failure.title).toBe("Couldn't check GitHub sign-in");
  expect(failed.failure.action).toBe("retry");

  const recovered: GithubReadinessSnapshot = {
    hosts: [
      {
        host: "github.com",
        state: "not_signed_in",
        login: null,
        message: null,
      },
    ],
    migration_notices: [],
  };
  read.mockResolvedValueOnce(recovered);
  await expect(store.refresh(true)).resolves.toBe(true);
  expect(store.getSnapshot()).toEqual({
    phase: "done",
    hosts: recovered.hosts,
    migration_notices: [],
    checking: false,
  });
});

function Probe({ readOnShow }: { readOnShow: boolean }) {
  const { checks, checkAgain } = useGithubChecks({ readOnShow });
  return (
    <div>
      <output aria-label="phase">{checks.phase}</output>
      <output aria-label="login">{checks.hosts[0]?.login ?? ""}</output>
      {checks.phase === "failed" && (
        <button type="button" onClick={() => void checkAgain()}>
          Retry
        </button>
      )}
    </div>
  );
}

test("useGithubChecks reads on mount when readOnShow is true, skips when false, and retries with force", async () => {
  bridge.invoke.mockResolvedValue(connected);
  render(<Probe readOnShow={false} />);
  await act(async () => {});
  expect(bridge.invoke).not.toHaveBeenCalled();
  expect(screen.getByLabelText("phase").textContent).toBe("idle");

  cleanup();
  bridge.invoke.mockRejectedValueOnce(new Error("offline"));
  render(<Probe readOnShow />);
  expect(await screen.findByRole("button", { name: "Retry" })).toBeTruthy();
  expect(bridge.invoke).toHaveBeenCalledWith("get_github_readiness", {
    force: false,
  });

  bridge.invoke.mockResolvedValueOnce(connected);
  screen.getByRole("button", { name: "Retry" }).click();
  await waitFor(() =>
    expect(screen.getByLabelText("login").textContent).toBe("octo"),
  );
  expect(bridge.invoke).toHaveBeenLastCalledWith("get_github_readiness", {
    force: true,
  });
});
