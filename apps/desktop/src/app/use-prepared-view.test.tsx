// @vitest-environment jsdom
import { StrictMode, type ReactElement } from "react";
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { lazyView, type PreloadableView } from "./lazy-view";
import { usePreparedView } from "./use-prepared-view";

afterEach(cleanup);

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

type Destination = "tickets" | "chats" | "automations" | "settings" | "broken";

test("keeps the outgoing view visible while an incoming lazy view chunk loads, never showing an empty pane", async () => {
  const chatsChunk = deferred<() => ReactElement>();
  const automationsChunk = deferred<() => ReactElement>();
  const settingsViewChunk = deferred<() => ReactElement>();
  const settingsNavChunk = deferred<() => ReactElement>();
  const brokenChunk = deferred<() => ReactElement>();
  const brokenLoad = vi.fn(() => brokenChunk.promise);

  const Chats = lazyView(() => chatsChunk.promise);
  const Automations = lazyView(() => automationsChunk.promise);
  const SettingsView = lazyView(() => settingsViewChunk.promise);
  const SettingsNav = lazyView(() => settingsNavChunk.promise);
  const Broken = lazyView(brokenLoad);

  const map: Record<Destination, readonly PreloadableView[]> = {
    tickets: [],
    chats: [Chats],
    automations: [Automations],
    settings: [SettingsView, SettingsNav],
    broken: [Broken],
  };

  function Shell({ dest }: { dest: Destination }) {
    const shown = usePreparedView(dest, dest, (d) => map[d]);
    return (
      <main data-testid="pane">
        {shown === "tickets" && <p>Tickets pane</p>}
        {shown === "chats" && <Chats />}
        {shown === "automations" && <Automations />}
        {shown === "settings" && (
          <>
            <SettingsNav />
            <SettingsView />
          </>
        )}
        {shown === "broken" && <Broken />}
      </main>
    );
  }

  const { rerender } = render(
    <StrictMode>
      <Shell dest="tickets" />
    </StrictMode>,
  );
  expect(screen.getByText("Tickets pane")).toBeTruthy();

  // Navigate to unloaded Chats: outgoing Tickets pane stays rendered while Chats loads.
  rerender(
    <StrictMode>
      <Shell dest="chats" />
    </StrictMode>,
  );
  expect(screen.getByText("Tickets pane")).toBeTruthy();
  expect(screen.getByTestId("pane").textContent).not.toBe("");

  // Returning to already-loaded Tickets cancels Chats' switch cleanly.
  rerender(
    <StrictMode>
      <Shell dest="tickets" />
    </StrictMode>,
  );
  await act(async () => {
    chatsChunk.resolve(() => <p>Chats pane</p>);
    await Promise.resolve();
  });
  expect(screen.getByText("Tickets pane")).toBeTruthy();

  // Already-loaded Chats switches synchronously without waiting.
  rerender(
    <StrictMode>
      <Shell dest="chats" />
    </StrictMode>,
  );
  expect(screen.getByText("Chats pane")).toBeTruthy();

  // Multi-view destination holds until BOTH chunks settle, even when one rejects.
  rerender(
    <StrictMode>
      <Shell dest="settings" />
    </StrictMode>,
  );
  expect(screen.getByText("Chats pane")).toBeTruthy();
  await act(async () => {
    settingsViewChunk.resolve(() => <p>Settings body</p>);
    await Promise.resolve();
  });
  expect(screen.getByText("Chats pane")).toBeTruthy();
  await act(async () => {
    settingsNavChunk.reject(new Error("nav load failed"));
    await Promise.resolve();
  });
  expect(screen.getByText("Settings body")).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain(
    "Couldn't load this view",
  );

  // Navigate to unloaded Automations, then supersede with broken before Automations resolves.
  rerender(
    <StrictMode>
      <Shell dest="automations" />
    </StrictMode>,
  );
  expect(screen.getByText("Settings body")).toBeTruthy();

  rerender(
    <StrictMode>
      <Shell dest="broken" />
    </StrictMode>,
  );
  expect(screen.getByText("Settings body")).toBeTruthy();

  await act(async () => {
    automationsChunk.resolve(() => <p>Automations pane</p>);
    await Promise.resolve();
  });
  // Stale Automations completion must not replace the outgoing view while Broken is pending.
  expect(screen.getByText("Settings body")).toBeTruthy();

  await act(async () => {
    brokenChunk.reject(
      new Error("Failed to fetch dynamically imported module"),
    );
    await Promise.resolve();
  });
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Couldn't load this view",
  );
  expect(brokenLoad).toHaveBeenCalledTimes(1);

  // Revisiting a failed view renders LoadFailure synchronously without retrying load().
  rerender(
    <StrictMode>
      <Shell dest="tickets" />
    </StrictMode>,
  );
  expect(screen.getByText("Tickets pane")).toBeTruthy();
  rerender(
    <StrictMode>
      <Shell dest="broken" />
    </StrictMode>,
  );
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Couldn't load this view",
  );
  expect(brokenLoad).toHaveBeenCalledTimes(1);
});

test("a failed speculative idle prefetch does not poison the first real visit", async () => {
  let attempt = 0;
  const retryChunk = deferred<() => ReactElement>();
  const Flaky = lazyView(() => {
    attempt += 1;
    if (attempt === 1)
      return Promise.reject(new Error("transient network error"));
    return retryChunk.promise;
  });

  await expect(Flaky.preload({ speculative: true })).rejects.toThrow(
    "transient network error",
  );
  expect(Flaky.hasFailed()).toBe(false);
  expect(Flaky.isLoaded()).toBe(false);

  function Shell({ dest }: { dest: "tickets" | "flaky" }) {
    const shown = usePreparedView(dest, dest, (d) =>
      d === "flaky" ? [Flaky] : [],
    );
    return <main>{shown === "tickets" ? <p>Tickets pane</p> : <Flaky />}</main>;
  }

  const { rerender } = render(
    <StrictMode>
      <Shell dest="tickets" />
    </StrictMode>,
  );
  rerender(
    <StrictMode>
      <Shell dest="flaky" />
    </StrictMode>,
  );
  // Outgoing pane stays visible while real visit retries loading.
  expect(screen.getByText("Tickets pane")).toBeTruthy();

  await act(async () => {
    retryChunk.resolve(() => <p>Flaky recovered</p>);
    await Promise.resolve();
  });
  expect(await screen.findByText("Flaky recovered")).toBeTruthy();
  expect(attempt).toBe(2);
});

test("real navigation joining an in-flight speculative prefetch latches failure without retrying", async () => {
  const chunk = deferred<() => ReactElement>();
  const load = vi.fn(() => chunk.promise);
  const View = lazyView(load);

  // Start speculative idle prefetch (still in flight).
  const specPromise = View.preload({ speculative: true }).catch(() => {});

  function Shell({ dest }: { dest: "tickets" | "view" }) {
    const shown = usePreparedView(dest, dest, (d) =>
      d === "view" ? [View] : [],
    );
    return <main>{shown === "tickets" ? <p>Tickets pane</p> : <View />}</main>;
  }

  const { rerender } = render(
    <StrictMode>
      <Shell dest="tickets" />
    </StrictMode>,
  );
  // User navigates while speculative prefetch is in flight.
  rerender(
    <StrictMode>
      <Shell dest="view" />
    </StrictMode>,
  );
  expect(screen.getByText("Tickets pane")).toBeTruthy();

  await act(async () => {
    chunk.reject(new Error("network down"));
    await specPromise;
    await Promise.resolve();
  });

  expect(View.hasFailed()).toBe(true);
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Couldn't load this view",
  );
  expect(load).toHaveBeenCalledTimes(1);
});
