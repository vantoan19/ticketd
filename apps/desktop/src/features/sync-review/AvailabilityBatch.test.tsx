// @vitest-environment jsdom
import {
  act,
  cleanup,
  render as renderView,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { syncReview, type Availability } from "@/lib/sync-review-api";
import {
  pollWorkspaceChanges,
  read,
  useRead,
  Visibility,
} from "@/lib/workspace-reads";
import { TestReads } from "@/lib/workspace-reads/testing";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import type { ReactNode } from "react";
import { useAvailability } from "./availability";

vi.mock("@/lib/api/changes", () => ({
  changesClient: { token: async () => 1 },
}));
vi.mock("@/lib/sync-review-api", () => ({
  syncReview: { availability: vi.fn(), download: vi.fn() },
}));
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const render = (view: ReactNode, signal = fakeChangeSignal()) =>
  renderView(view, {
    wrapper: ({ children }) => (
      <TestReads signal={signal}>{children}</TestReads>
    ),
  });

function Names({ id }: { id: string }) {
  const availability = useAvailability([id]);
  return <p>{`${id}: ${availability.of(id)?.state ?? "unknown"}`}</p>;
}
const cards = (
  <>
    <Names id="a" />
    <Names id="b" />
    <Names id="c" />
  </>
);

test("cards that ask in the same turn share one availability read, each seeing only its own file", async () => {
  const states: Availability[] = [
    { id: "a", state: "downloaded", progress: null },
    { id: "b", state: "not_downloaded", progress: null },
    { id: "c", state: "downloading", progress: 10 },
  ];
  vi.mocked(syncReview.availability).mockImplementation(async (ids) =>
    states.filter((item) => ids.includes(item.id)),
  );
  const signal = fakeChangeSignal();
  render(cards, signal);
  expect(await screen.findByText("b: not_downloaded")).toBeTruthy();
  expect(screen.getByText("a: downloaded")).toBeTruthy();
  expect(screen.getByText("c: downloading")).toBeTruthy();
  expect(syncReview.availability).toHaveBeenCalledTimes(1);
  expect(syncReview.availability).toHaveBeenCalledWith(["a", "b", "c"]);
  // A Workspace change asks again, once for all of them.
  vi.mocked(syncReview.availability).mockClear();
  states[1] = { id: "b", state: "downloaded", progress: null };
  await act(async () => {
    signal.change();
  });
  expect(await screen.findByText("b: downloaded")).toBeTruthy();
  expect(syncReview.availability).toHaveBeenCalledTimes(1);
});

test("the shared Workspace poll refreshes only visible, downloading Files while the token is unchanged", async ({
  onTestFinished,
}) => {
  vi.useFakeTimers();
  onTestFinished(() => {
    vi.useRealTimers();
  });
  let progress = 10;
  const availability = vi.mocked(syncReview.availability);
  availability.mockImplementation(async (ids) =>
    ids.map((id) => ({
      id,
      state: id === "local" || progress === 100 ? "downloaded" : "downloading",
      progress: id === "local" || progress === 100 ? null : progress,
    })),
  );
  const readTickets = vi.fn(async () => "ticket rows");
  const tickets = read({
    key: "progress-test-tickets",
    call: readTickets,
    failure: "read tickets",
  });
  function TicketList() {
    return <p>{useRead(tickets, "all").value}</p>;
  }
  function Progress({ title }: { title: string }) {
    const result = useAvailability(["download"]);
    return (
      <output aria-label={title}>
        {result.of("download")?.progress ?? result.of("download")?.state}
      </output>
    );
  }
  const signal = pollWorkspaceChanges();
  const view = (hidden: boolean) => (
    <TestReads signal={signal}>
      <TicketList />
      <Visibility hidden={hidden}>
        <Progress title="First reader" />
        <Progress title="Second reader" />
      </Visibility>
      <Names id="local" />
    </TestReads>
  );
  const { rerender } = renderView(view(false));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByLabelText("First reader").textContent).toBe("10");
  expect(screen.getByText("ticket rows")).toBeTruthy();
  availability.mockClear();
  progress = 65;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(screen.getByLabelText("First reader").textContent).toBe("65");
  expect(screen.getByLabelText("Second reader").textContent).toBe("65");
  expect(availability.mock.calls).toEqual([[["download"]]]);
  expect(readTickets).toHaveBeenCalledTimes(1);

  availability.mockClear();
  rerender(view(true));
  progress = 100;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(availability).not.toHaveBeenCalled();
  rerender(view(false));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(screen.getByLabelText("First reader").textContent).toBe("downloaded");
  availability.mockClear();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(availability).not.toHaveBeenCalled();
});

test("a failed shared read fails each asker alone and leaves what it knew", async () => {
  vi.mocked(syncReview.availability).mockRejectedValue(new Error("offline"));
  render(cards);
  expect(await screen.findByText("a: unknown")).toBeTruthy();
  expect(syncReview.availability).toHaveBeenCalledTimes(1);
});

function Readers({ ids, name }: { ids: string[]; name: string }) {
  const result = useAvailability(ids);
  return (
    <output aria-label={name}>
      {ids.map((id) => result.of(id)?.id ?? "?").join(",")}
    </output>
  );
}

test.each([51, 50])(
  "readers asking for 600 and 451 IDs get their own results with %i shared IDs",
  async (overlap) => {
    vi.mocked(syncReview.availability).mockImplementation(async (ids) => {
      if (ids.length > 1000) throw new Error("invalid Attachments");
      return ids.map((id) => ({
        id,
        state: "not_downloaded",
        progress: null,
      }));
    });
    const first = Array.from({ length: 600 }, (_, index) => String(index));
    const second = Array.from({ length: 451 }, (_, index) =>
      String(600 - overlap + index),
    );
    await act(async () => {
      render(
        <>
          <Readers ids={first} name="First reader" />
          <Readers ids={second} name="Second reader" />
        </>,
      );
    });
    expect(
      vi.mocked(syncReview.availability).mock.calls.map(([ids]) => ids.length),
    ).toEqual(overlap === 51 ? [1000] : [1000, 1]);
    expect(screen.getByLabelText("First reader").textContent).toBe(
      first.join(","),
    );
    expect(screen.getByLabelText("Second reader").textContent).toBe(
      second.join(","),
    );
  },
);

test("a later partial failure retains the last confirmed state for the failed IDs", async () => {
  const ids = Array.from({ length: 1001 }, (_, index) => String(index));
  let refreshed = false;
  vi.mocked(syncReview.availability).mockImplementation(async (asked) => {
    if (refreshed && asked.includes("1000")) throw new Error("unavailable");
    return asked.map((id) => ({
      id,
      state: refreshed ? "downloaded" : "not_downloaded",
      progress: null,
    }));
  });
  function Reader() {
    const availability = useAvailability(ids);
    return (
      <output>
        {availability.of("0")?.state}/{availability.of("1000")?.state}
      </output>
    );
  }
  const signal = fakeChangeSignal();
  render(<Reader />, signal);
  expect(await screen.findByText("not_downloaded/not_downloaded")).toBeTruthy();
  refreshed = true;
  await act(async () => {
    signal.change();
  });
  expect(screen.getByText("downloaded/not_downloaded")).toBeTruthy();
});

test.each([999, 1000, 1001])(
  "a sync-disabled Workspace returns local states for %i distinct Attachments",
  async (count) => {
    const ids = Array.from({ length: count - 1 }, (_, index) => String(index));
    const requested = [...ids, "absent", "0", "absent"];
    vi.mocked(syncReview.availability).mockImplementation(async (ids) => {
      if (ids.length > 1000) throw new Error("invalid Attachments");
      return ids
        .filter((id) => id !== "absent")
        .map((id) => ({ id, state: "downloaded", progress: null }));
    });
    function Reader() {
      const availability = useAvailability(requested);
      const local = ids.filter(
        (id) => availability.of(id)?.state === "downloaded",
      );
      return (
        <output aria-label="Local files">
          {local.join(",")}/
          {availability.knownFor("absent") ? "omitted" : "unconfirmed"}/
          {availability.of("absent")?.state}
        </output>
      );
    }
    await act(async () => {
      render(<Reader />);
    });
    const calls = vi
      .mocked(syncReview.availability)
      .mock.calls.map(([ids]) => ids);
    expect(calls.map((ids) => ids.length)).toEqual(
      count === 1001 ? [1000, 1] : [count],
    );
    expect(calls.flat()).toEqual([...ids, "absent"]);
    expect(screen.getByLabelText("Local files").textContent).toBe(
      `${ids.join(",")}/omitted/`,
    );
  },
);

test("availability waits while its view is hidden and catches up once", async () => {
  const signal = fakeChangeSignal();
  const view = (hidden: boolean) => (
    <Visibility hidden={hidden}>{cards}</Visibility>
  );
  vi.mocked(syncReview.availability).mockResolvedValue([]);
  const mounted = render(view(false), signal);
  await act(async () => {});
  expect(syncReview.availability).toHaveBeenCalledOnce();
  await act(async () => mounted.rerender(view(true)));
  await act(async () => signal.change());
  await act(async () => signal.change());
  expect(syncReview.availability).toHaveBeenCalledOnce();
  await act(async () => mounted.rerender(view(false)));
  expect(syncReview.availability).toHaveBeenCalledTimes(2);
  await act(async () => mounted.rerender(view(true)));
  await act(async () => mounted.rerender(view(false)));
  expect(syncReview.availability).toHaveBeenCalledTimes(2);
});

test("a second reader reuses a File's current storage answer", async () => {
  vi.mocked(syncReview.availability).mockResolvedValue([
    { id: "a", state: "downloaded", progress: null },
  ]);
  const view = render(<Names id="a" />);
  expect(await screen.findByText("a: downloaded")).toBeTruthy();
  await act(async () => {
    view.rerender(
      <>
        <Names id="a" />
        <Names id="a" />
      </>,
    );
  });
  expect(screen.getAllByText("a: downloaded")).toHaveLength(2);
  expect(syncReview.availability).toHaveBeenCalledTimes(1);
});
