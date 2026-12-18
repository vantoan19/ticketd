// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { WaitingGate } from "@/components/ui/waiting";
import {
  byOffset,
  pagedRead,
  read,
  usePagedRead,
  useRead,
} from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { applyTokens, reducedTokens, rootTokens } from "@/test/motion-tokens";
import { useWaiting, useWaitingDelay, type WaitingState } from "@/lib/waiting";

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function ProbeRegion<V>({
  state,
  loadingLabel,
  loading,
  empty,
  children,
}: {
  state: WaitingState<V>;
  loadingLabel: string;
  loading: ReactNode;
  empty?: ReactNode;
  children: (value: V) => ReactNode;
}) {
  if (!state.ready && state.failure) {
    return (
      <FailureState
        failure={state.failure}
        onRetry={() => void state.retry()}
      />
    );
  }
  if (state.placeholder) {
    return (
      <WaitingGate when label={loadingLabel}>
        {loading}
      </WaitingGate>
    );
  }
  if (state.empty && empty !== undefined) return <>{empty}</>;
  if (state.value !== undefined) {
    return (
      <>
        {state.failure && (
          <FailureAlert
            size="compact"
            failure={state.failure}
            onRetry={() => void state.retry()}
          />
        )}
        {children(state.value)}
      </>
    );
  }
  return null;
}

function Probe({ call }: { call: () => Promise<string[]> }) {
  const spec = read({ key: "probe", call, failure: "load items" });
  const state = useWaiting(useRead(spec, null));
  return (
    <ProbeRegion
      state={state}
      loadingLabel="Loading items"
      loading={<Skeleton className="h-4 w-24" />}
      empty={<p>No items yet</p>}
    >
      {(items) => (
        <ul>
          {items.map((item) => (
            <li key={item}>{item}</li>
          ))}
        </ul>
      )}
    </ProbeRegion>
  );
}

test("a read answering within 300 ms never shows a placeholder or announcement", async () => {
  const pending = deferred<string[]>();
  render(
    <TestReads>
      <Probe call={() => pending.promise} />
    </TestReads>,
  );

  act(() => void vi.advanceTimersByTime(299));
  expect(screen.queryByRole("status", { name: "Loading items" })).toBeNull();
  expect(document.querySelector('[data-slot="skeleton"]')).toBeNull();
  expect(screen.queryByText("No items yet")).toBeNull();

  await act(async () => pending.resolve(["First"]));
  expect(screen.getByText("First")).toBeTruthy();
  expect(screen.queryByRole("status", { name: "Loading items" })).toBeNull();
});

test("a read longer than 300 ms shows one placeholder region after 300 ms and clears immediately on answer", async () => {
  const pending = deferred<string[]>();
  render(
    <TestReads>
      <Probe call={() => pending.promise} />
    </TestReads>,
  );

  act(() => void vi.advanceTimersByTime(300));
  expect(screen.getAllByRole("status", { name: "Loading items" })).toHaveLength(
    1,
  );
  const skeleton = document.querySelector('[data-slot="skeleton"]');
  expect(skeleton).not.toBeNull();
  expect(skeleton?.hasAttribute("data-immediate")).toBe(true);

  await act(async () => pending.resolve(["Ready"]));
  expect(screen.getByText("Ready")).toBeTruthy();
  expect(screen.queryByRole("status", { name: "Loading items" })).toBeNull();
});

test("empty state appears only after a successful empty answer, never before or on failure", async () => {
  const first = deferred<string[]>();
  const call = vi
    .fn<() => Promise<string[]>>()
    .mockReturnValueOnce(first.promise)
    .mockRejectedValueOnce(new Error("locked"))
    .mockResolvedValueOnce([]);
  const spec = read({ key: "empty-after", call, failure: "load items" });
  function View() {
    const state = useWaiting(useRead(spec, null));
    return (
      <ProbeRegion
        state={state}
        loadingLabel="Loading items"
        loading={<Skeleton className="h-4 w-24" />}
        empty={<p>No items yet</p>}
      >
        {(items) => <p>{items.join(",")}</p>}
      </ProbeRegion>
    );
  }
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <View />
    </TestReads>,
  );

  // While waiting (both <300ms and >=300ms), never shows empty.
  act(() => void vi.advanceTimersByTime(350));
  expect(screen.queryByText("No items yet")).toBeNull();
  expect(screen.getByRole("status", { name: "Loading items" })).toBeTruthy();

  // First answer is empty -> now empty state renders.
  await act(async () => first.resolve([]));
  expect(screen.getByText("No items yet")).toBeTruthy();

  // A failed refresh after an empty answer hides "empty" and offers Retry instead.
  await act(async () => signal.change());
  expect(screen.queryByText("No items yet")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(
    "Couldn't load items",
  );
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();

  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  });
  expect(screen.getByText("No items yet")).toBeTruthy();
});

test("failed refresh keeps the last value and offers Retry via describeFailure", async () => {
  const signal = fakeChangeSignal();
  const call = vi
    .fn<() => Promise<string[]>>()
    .mockResolvedValueOnce(["Kept row"])
    .mockRejectedValueOnce(new Error("disk busy"))
    .mockResolvedValueOnce(["Updated row"]);
  const spec = read({ key: "kept-on-fail", call, failure: "load items" });
  function View() {
    const state = useWaiting(useRead(spec, null));
    return (
      <ProbeRegion
        state={state}
        loadingLabel="Loading items"
        loading={<Skeleton className="h-4 w-24" />}
      >
        {(items) => <p>{items.join(",")}</p>}
      </ProbeRegion>
    );
  }
  render(
    <TestReads signal={signal}>
      <View />
    </TestReads>,
  );
  await act(async () => {});
  expect(screen.getByText("Kept row")).toBeTruthy();

  await act(async () => signal.change());
  expect(screen.getByText("Kept row")).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain(
    "Couldn't load items",
  );

  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  });
  expect(screen.getByText("Updated row")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
});

test("reduced motion keeps the 300 ms loading delay", async () => {
  const restore = applyTokens({ ...rootTokens, ...reducedTokens });
  try {
    const pending = deferred<string[]>();
    render(
      <TestReads>
        <Probe call={() => pending.promise} />
      </TestReads>,
    );
    act(() => void vi.advanceTimersByTime(299));
    expect(screen.queryByRole("status", { name: "Loading items" })).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    expect(screen.getByRole("status", { name: "Loading items" })).toBeTruthy();
    await act(async () => pending.resolve(["Done"]));
    expect(screen.getByText("Done")).toBeTruthy();
  } finally {
    restore();
  }
});

test("works over usePagedRead with keepPreviousData, holding empty states until new arguments answer", async () => {
  const nextScope = deferred<string[]>();
  const call = vi
    .fn<(scope: string, offset: number) => Promise<string[]>>()
    .mockResolvedValueOnce([])
    .mockReturnValueOnce(nextScope.promise);
  const spec = pagedRead({
    key: "paged-waiting",
    call,
    next: byOffset<string>(10),
    join: (pages) => pages.flat(),
    failure: "load rows",
    more: "load more rows",
  });
  function PagedProbe({ scope }: { scope: string }) {
    const state = useWaiting(
      usePagedRead(spec, scope, { keepPreviousData: true }),
      { resetKey: scope },
    );
    return (
      <ProbeRegion
        state={state}
        loadingLabel="Loading rows"
        loading={<Skeleton className="h-4 w-24" />}
        empty={<p>Nothing here</p>}
      >
        {(rows) => <p>{rows.join(",")}</p>}
      </ProbeRegion>
    );
  }
  const { rerender } = render(
    <TestReads>
      <PagedProbe scope="empty" />
    </TestReads>,
  );
  await act(async () => {});
  expect(screen.getByText("Nothing here")).toBeTruthy();

  rerender(
    <TestReads>
      <PagedProbe scope="filled" />
    </TestReads>,
  );
  act(() => void vi.advanceTimersByTime(299));
  expect(screen.queryByText("Nothing here")).toBeNull();
  expect(screen.queryByRole("status", { name: "Loading rows" })).toBeNull();

  act(() => void vi.advanceTimersByTime(1));
  expect(screen.getByRole("status", { name: "Loading rows" })).toBeTruthy();

  await act(async () => nextScope.resolve(["Row 1"]));
  expect(screen.getByText("Row 1")).toBeTruthy();
  expect(screen.queryByRole("status", { name: "Loading rows" })).toBeNull();
});

test("useWaitingDelay has no minimum display time and resets across resetKey changes", () => {
  function DelayProbe({ waiting, id }: { waiting: boolean; id: string }) {
    const slow = useWaitingDelay(waiting, id);
    return <output>{slow ? "slow" : "quiet"}</output>;
  }
  const { rerender } = render(<DelayProbe waiting id="a" />);
  act(() => void vi.advanceTimersByTime(200));
  expect(screen.getByRole("status").textContent).toBe("quiet");

  // Switching resetKey restarts the 300ms clock cleanly.
  rerender(<DelayProbe waiting id="b" />);
  act(() => void vi.advanceTimersByTime(299));
  expect(screen.getByRole("status").textContent).toBe("quiet");
  act(() => void vi.advanceTimersByTime(1));
  expect(screen.getByRole("status").textContent).toBe("slow");

  // Clearing waiting hides immediately with zero minimum display time.
  rerender(<DelayProbe waiting={false} id="b" />);
  expect(screen.getByRole("status").textContent).toBe("quiet");
});
