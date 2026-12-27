// @vitest-environment jsdom
import { act, render, renderHook, waitFor } from "@testing-library/react";
import { isCancelledError } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Ticket } from "@/lib/api/client";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { read } from "./catalog";
import { fakeChangeSignal } from "./fake-signal";
import { useReads } from "./reads-context";
import { deferred, settle, wrap } from "./test-support";
import { TestReads } from "./testing";
import { useRead } from "./use-read";
import { useReadMany } from "./use-read-many";
import { useReplaced } from "./use-replaced";
import { useWrote } from "./use-wrote";
import { Visibility } from "./Visibility";
import { WorkspaceReads } from "./WorkspaceReads";

const token = vi.hoisted(() => vi.fn<() => Promise<number>>());
vi.mock("@/lib/api/changes", () => ({ changesClient: { token } }));

const ticket = (title: string) =>
  ({ reference: "T-1", title }) as unknown as Ticket;

// Reads a Ticket's title, and says a returned Ticket fills it.
const titleRead = (
  call: (reference: string) => Promise<string>,
  key = "ticket-title",
) =>
  read({
    key,
    call,
    failure: "load the title",
    seededBy: { ticket: (t) => ({ args: t.reference, value: t.title }) },
  });

function mount(
  spec: ReturnType<typeof titleRead>,
  signal = fakeChangeSignal(),
) {
  return renderHook(
    () => ({
      read: useRead(spec, "T-1"),
      wrote: useWrote(),
      version: useWorkspaceChange(),
    }),
    { wrapper: wrap(signal) },
  );
}

describe("own write", () => {
  it("shows the returned Ticket at once, reads the token before anything is re-read, then re-reads once and moves the shared version", async () => {
    const catchUp = deferred<void>();
    const signal = fakeChangeSignal(() => catchUp.promise);
    const call = vi
      .fn<(reference: string) => Promise<string>>()
      .mockResolvedValueOnce("Before")
      .mockResolvedValue("After");
    const { result } = mount(titleRead(call), signal);
    await waitFor(() => expect(result.current.read.value).toBe("Before"));
    const version = result.current.version;

    let done = false;
    let wrote!: Promise<void>;
    act(() => {
      wrote = result.current.wrote({ ticket: ticket("Seeded") }).then(() => {
        done = true;
      });
    });
    await waitFor(() => expect(result.current.read.value).toBe("Seeded"));
    expect(signal.catchUps).toBe(1);
    expect(call).toHaveBeenCalledTimes(1);
    expect(result.current.version).toBe(version);

    await act(async () => catchUp.resolve());
    await act(async () => wrote);
    expect(done).toBe(true);
    expect(call).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(result.current.read.value).toBe("After"));
    expect(result.current.version).toBe(version + 1);
  });

  it("drops the late answer of a read sent before the write", async () => {
    const old = deferred<string>();
    const call = vi
      .fn<(reference: string) => Promise<string>>()
      .mockReturnValueOnce(old.promise)
      .mockResolvedValue("post-write");
    const { result } = mount(titleRead(call));
    await waitFor(() => expect(call).toHaveBeenCalledTimes(1));

    await act(async () => result.current.wrote());
    old.resolve("pre-write");
    await settle();
    expect(result.current.read.value).toBe("post-write");
    expect(call).toHaveBeenCalledTimes(2);
  });

  it("does not let a read sent before the seed overwrite the seeded Ticket", async () => {
    const old = deferred<string>();
    const refetch = deferred<string>();
    const call = vi
      .fn<(reference: string) => Promise<string>>()
      .mockReturnValueOnce(old.promise)
      .mockReturnValue(refetch.promise);
    const { result } = mount(titleRead(call));
    await waitFor(() => expect(call).toHaveBeenCalledTimes(1));

    act(() => void result.current.wrote({ ticket: ticket("Seeded") }));
    old.resolve("pre-write");
    await settle();
    expect(result.current.read.value).toBe("Seeded");
    refetch.resolve("post-write");
    await waitFor(() => expect(result.current.read.value).toBe("post-write"));
  });

  it("reuses a read sent after the write was reported", async () => {
    const catchUp = deferred<void>();
    const signal = fakeChangeSignal(() => catchUp.promise);
    const answer = deferred<string>();
    const call = vi.fn(() => answer.promise);
    const spec = titleRead(call);
    function Reader() {
      return <output>{useRead(spec, "T-1").value}</output>;
    }
    function Writer({ later }: { later: boolean }) {
      const wrote = useWrote();
      return (
        <>
          <button onClick={() => void wrote()}>write</button>
          {later && <Reader />}
        </>
      );
    }
    const tree = (later: boolean) => (
      <TestReads signal={signal}>
        <Writer later={later} />
      </TestReads>
    );
    const { rerender, getByText, getByRole } = render(tree(false));
    act(() => getByText("write").click());
    rerender(tree(true));
    await settle();
    expect(call).toHaveBeenCalledTimes(1);
    await act(async () => catchUp.resolve());
    await settle();
    expect(call).toHaveBeenCalledTimes(1);
    answer.resolve("value");
    await waitFor(() => expect(getByRole("status").textContent).toBe("value"));
    expect(call).toHaveBeenCalledTimes(1);
  });

  it("resolves a Retry cancelled by the write only once the write's re-read has answered", async () => {
    const catchUp = deferred<void>();
    const signal = fakeChangeSignal(() => catchUp.promise);
    const retried = deferred<string>();
    const call = vi
      .fn<(reference: string) => Promise<string>>()
      .mockResolvedValueOnce("Before")
      .mockReturnValueOnce(retried.promise)
      .mockResolvedValue("After");
    const { result } = mount(titleRead(call), signal);
    await waitFor(() => expect(result.current.read.value).toBe("Before"));

    let resolved = false;
    act(() => {
      void result.current.read.retry().then(() => {
        resolved = true;
      });
    });
    await settle();
    expect(call).toHaveBeenCalledTimes(2);
    // The write drops the Retry's read, which may not include it, and reads
    // again once the token has been read.
    act(() => void result.current.wrote());
    retried.resolve("Before the write");
    await settle();
    expect(resolved).toBe(false);
    expect(result.current.read.value).toBe("Before");

    await act(async () => catchUp.resolve());
    await waitFor(() => expect(resolved).toBe(true));
    expect(result.current.read.value).toBe("After");
    expect(call).toHaveBeenCalledTimes(3);
  });

  it("resolves a Retry at once when its view is hidden while it waits for the write's re-read", async () => {
    const catchUp = deferred<void>();
    const signal = fakeChangeSignal(() => catchUp.promise);
    const retried = deferred<string>();
    const call = vi
      .fn<(reference: string) => Promise<string>>()
      .mockResolvedValueOnce("Before")
      .mockReturnValueOnce(retried.promise)
      .mockResolvedValue("After");
    const spec = titleRead(call, "retry-hidden");
    let hidden = false;
    const { result, rerender } = renderHook(
      () => ({ read: useRead(spec, "T-1"), wrote: useWrote() }),
      {
        wrapper: ({ children }) => (
          <TestReads signal={signal}>
            <Visibility hidden={hidden}>{children}</Visibility>
          </TestReads>
        ),
      },
    );
    await waitFor(() => expect(result.current.read.value).toBe("Before"));
    let resolved = false;
    act(() => {
      void result.current.read.retry().then(() => {
        resolved = true;
      });
    });
    await settle();
    act(() => void result.current.wrote());
    await settle();
    expect(resolved).toBe(false);

    hidden = true;
    rerender();
    await settle();
    expect(resolved).toBe(true);
  });

  it("never rejects, even when the token cannot be read or a re-read fails", async () => {
    const signal = fakeChangeSignal(() =>
      Promise.reject(new Error("no token")),
    );
    const call = vi
      .fn<(reference: string) => Promise<string>>()
      .mockResolvedValueOnce("Before")
      .mockRejectedValue(new Error("locked"));
    const { result } = mount(titleRead(call), signal);
    await waitFor(() => expect(result.current.read.value).toBe("Before"));
    await act(async () => {
      await expect(result.current.wrote()).resolves.toBeUndefined();
    });
    expect(result.current.read.value).toBe("Before");
    expect(result.current.read.failure).not.toBeNull();
  });
});

describe("a replaced Workspace", () => {
  it("reads the new token first, then drops every cached value and reads what is visible again", async () => {
    const catchUp = deferred<void>();
    const signal = fakeChangeSignal(() => catchUp.promise);
    const call = vi
      .fn<(reference: string) => Promise<string>>()
      .mockResolvedValueOnce("Before")
      .mockResolvedValue("After");
    const spec = titleRead(call, "replaced-visible");
    const { result } = renderHook(
      () => ({
        read: useRead(spec, "T-1"),
        replaced: useReplaced(),
        version: useWorkspaceChange(),
      }),
      { wrapper: wrap(signal) },
    );
    await waitFor(() => expect(result.current.read.value).toBe("Before"));
    const version = result.current.version;

    let done = false;
    act(() => {
      void result.current.replaced().then(() => {
        done = true;
      });
    });
    await settle();
    // The poll must count the new Workspace's token as seen before anything
    // is read again, so it starts no second wave.
    expect(signal.catchUps).toBe(1);
    expect(result.current.read.value).toBe("Before");
    expect(call).toHaveBeenCalledTimes(1);

    await act(async () => catchUp.resolve());
    await waitFor(() => expect(result.current.read.value).toBe("After"));
    expect(done).toBe(true);
    expect(result.current.version).toBe(version + 1);
  });

  it("shows no failure from before the replace while the read is read again", async () => {
    const again = deferred<string>();
    const call = vi
      .fn<(reference: string) => Promise<string>>()
      .mockRejectedValueOnce(new Error("locked"))
      .mockResolvedValueOnce("Good")
      .mockReturnValueOnce(again.promise);
    const spec = titleRead(call, "replaced-failure");
    const { result } = renderHook(
      () => ({ read: useRead(spec, "T-1"), replaced: useReplaced() }),
      { wrapper: wrap() },
    );
    await waitFor(() => expect(result.current.read.status).toBe("failed"));
    await act(async () => result.current.read.retry());
    expect(result.current.read.value).toBe("Good");

    act(() => void result.current.replaced());
    await settle();
    expect(call).toHaveBeenCalledTimes(3);
    expect(result.current.read.failure).toBeNull();
    expect(result.current.read.status).toBe("loading");

    await act(async () => again.resolve("Fresh"));
    expect(result.current.read.value).toBe("Fresh");
  });

  it("shows no failure of a read that never succeeded once the Workspace is replaced", async () => {
    const again = deferred<string>();
    const call = vi
      .fn<(reference: string) => Promise<string>>()
      .mockRejectedValueOnce(new Error("locked"))
      .mockReturnValueOnce(again.promise);
    const spec = titleRead(call, "replaced-never-answered");
    const { result } = renderHook(
      () => ({ read: useRead(spec, "T-1"), replaced: useReplaced() }),
      { wrapper: wrap() },
    );
    await waitFor(() => expect(result.current.read.status).toBe("failed"));

    act(() => void result.current.replaced());
    await settle();
    expect(result.current.read.failure).toBeNull();
    expect(result.current.read.status).toBe("loading");
  });

  it("does not show a hidden read's old value when it is shown again", async () => {
    const signal = fakeChangeSignal();
    const call = vi
      .fn<(reference: string) => Promise<string>>()
      .mockResolvedValueOnce("Before")
      .mockResolvedValue("After");
    const spec = titleRead(call, "replaced-hidden");
    const seen: (string | undefined)[] = [];
    function Reader() {
      const value = useRead(spec, "T-1").value;
      seen.push(value);
      return <output>{value}</output>;
    }
    function Replace() {
      const replaced = useReplaced();
      return <button onClick={() => void replaced()}>replace</button>;
    }
    const tree = (hidden: boolean) => (
      <TestReads signal={signal}>
        <Replace />
        <Visibility hidden={hidden}>
          <Reader />
        </Visibility>
      </TestReads>
    );
    const { rerender, getByText, findByText } = render(tree(false));
    await findByText("Before");
    rerender(tree(true));
    await act(async () => getByText("replace").click());
    seen.length = 0;
    rerender(tree(false));
    await findByText("After");
    expect(seen).not.toContain("Before");
  });
});

describe("outside change during wrote() catchUp", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    token.mockReset();
  });
  afterEach(() => vi.useRealTimers());

  it("holds a newly mounted read until catchUp settles so an outside change is not masked", async () => {
    const catchUpToken = deferred<number>();
    const earlyRead = deferred<string>();
    let dbTitle = "Old";
    token
      .mockResolvedValueOnce(1)
      .mockReturnValueOnce(catchUpToken.promise)
      .mockResolvedValue(2);

    const call = vi.fn(() => {
      const snapshot = dbTitle;
      return snapshot === "Old" ? earlyRead.promise : Promise.resolve(snapshot);
    });
    const spec = read({ key: "catchup-mask", call, failure: "load title" });
    function Reader() {
      const state = useRead(spec, null);
      return (
        <output>
          {state.value ?? ""}:{String(state.current)}
        </output>
      );
    }
    function ChangeView() {
      const version = useWorkspaceChange();
      const [seen, setSeen] = useState("");
      useEffect(() => {
        setSeen(dbTitle);
      }, [version]);
      return <div data-testid="change-view">{seen}</div>;
    }
    let wrote!: () => Promise<void>;
    function Writer({ open }: { open: boolean }) {
      wrote = useWrote();
      return open ? (
        <>
          <Reader />
          <ChangeView />
        </>
      ) : null;
    }

    const { rerender, getByRole, getByTestId } = render(
      <WorkspaceReads>
        <Writer open={false} />
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });

    // Unrelated desktop write starts catchUp; Ticket opens while catchUp is in flight.
    act(() => {
      void wrote();
    });
    rerender(
      <WorkspaceReads>
        <Writer open />
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });

    // Outside change commits before catchUp finishes reading token 2.
    dbTitle = "New";
    await act(async () => {
      catchUpToken.resolve(2);
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => {
      earlyRead.resolve("Old");
      await vi.advanceTimersByTimeAsync(2000);
    });

    expect(getByRole("status").textContent).toBe("New:true");
    expect(getByTestId("change-view").textContent).toBe("New");
    expect(call).toHaveBeenCalledTimes(1);
  });

  it("cancels a superseded gated read without calling spec.call or recording a failure", async () => {
    const catchUpToken = deferred<number>();
    token
      .mockResolvedValueOnce(1)
      .mockReturnValueOnce(catchUpToken.promise)
      .mockResolvedValue(2);
    const call = vi.fn(async () => "Fresh");
    const spec = read({ key: "gated-superseded", call, failure: "load item" });
    let readsApi!: ReturnType<typeof useReads>;
    let state!: ReturnType<typeof useRead<null, string>>;
    function Probe() {
      readsApi = useReads("probe");
      state = useRead(spec, null);
      return null;
    }
    let wrote!: () => Promise<void>;
    function Writer({ open }: { open: boolean }) {
      wrote = useWrote();
      return open ? <Probe /> : null;
    }

    const { rerender } = render(
      <WorkspaceReads>
        <Writer open={false} />
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });

    act(() => {
      void wrote();
    });
    rerender(
      <WorkspaceReads>
        <Writer open />
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });

    // Capture the gated promise directly and supersede before catchUp resolves.
    const gated = readsApi.gate(call);
    const rejection = gated.catch((error: unknown) => error);
    act(() => {
      readsApi.changed();
    });
    await act(async () => {
      catchUpToken.resolve(2);
      await vi.advanceTimersByTimeAsync(0);
    });

    const err = await rejection;
    expect(isCancelledError(err)).toBe(true);
    expect(readsApi.failure([spec.key, null])).toBeUndefined();
    expect(state.failure).toBeNull();
    expect(state.status).not.toBe("error");
    // The superseded gated call itself never ran; the replacement read after changed() ran once.
    expect(call).toHaveBeenCalledTimes(1);
  });

  it("does not call a non-batched useReadMany read when unmounted while gated", async () => {
    const catchUpToken = deferred<number>();
    token
      .mockResolvedValueOnce(1)
      .mockReturnValueOnce(catchUpToken.promise)
      .mockResolvedValue(2);
    const call = vi.fn(async (id: string) => `val:${id}`);
    const spec = read({ key: "gated-many", call, failure: "load item" });
    function Many() {
      useReadMany(spec, ["a"]);
      return null;
    }
    let wrote!: () => Promise<void>;
    function Writer({ open }: { open: boolean }) {
      wrote = useWrote();
      return open ? <Many /> : null;
    }

    const { rerender } = render(
      <WorkspaceReads>
        <Writer open={false} />
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });

    act(() => {
      void wrote();
    });
    rerender(
      <WorkspaceReads>
        <Writer open />
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });

    // Unmount while still waiting on catchUp.
    rerender(
      <WorkspaceReads>
        <Writer open={false} />
      </WorkspaceReads>,
    );
    await act(async () => {
      catchUpToken.resolve(2);
      await vi.advanceTimersByTimeAsync(0);
    });

    expect(call).not.toHaveBeenCalled();
  });

  it("supersedes a read that started after the catchUp sampling window timed out", async () => {
    const catchUpToken = deferred<number>();
    const earlyRead = deferred<string>();
    let dbTitle = "Old";
    let reads = 0;
    token
      .mockResolvedValueOnce(1)
      .mockReturnValueOnce(catchUpToken.promise)
      .mockResolvedValue(2);

    const call = vi.fn(() => {
      reads += 1;
      return reads === 1 ? earlyRead.promise : Promise.resolve(dbTitle);
    });
    const spec = read({ key: "catchup-timeout", call, failure: "load title" });
    function Reader() {
      const state = useRead(spec, null);
      return (
        <output>
          {state.value ?? ""}:{String(state.current)}
        </output>
      );
    }
    let wrote!: () => Promise<void>;
    function Writer({ open }: { open: boolean }) {
      wrote = useWrote();
      return open ? <Reader /> : null;
    }

    const { rerender, getByRole } = render(
      <WorkspaceReads>
        <Writer open={false} />
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });

    act(() => {
      void wrote();
    });
    rerender(
      <WorkspaceReads>
        <Writer open />
      </WorkspaceReads>,
    );
    // Past the 100ms bound, the read begins before catchUp answers.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(100);
    });
    expect(reads).toBe(1);

    dbTitle = "New";
    await act(async () => {
      catchUpToken.resolve(2);
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => {
      earlyRead.resolve("Old");
      await vi.advanceTimersByTimeAsync(0);
    });

    expect(getByRole("status").textContent).toBe("New:true");
    expect(reads).toBe(2);
  });
});
