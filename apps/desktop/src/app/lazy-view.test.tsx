// @vitest-environment jsdom
import { afterEach, expect, test, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { lazyView } from "./lazy-view";

afterEach(cleanup);

function Greeting({ name }: { name: string }) {
  return <p>Hello {name}</p>;
}

test("a view loads on first render", async () => {
  const View = lazyView(() => Promise.resolve(Greeting));
  expect(View.isLoaded()).toBe(false);
  render(<View name="Ada" />);
  expect(await screen.findByText("Hello Ada")).toBeTruthy();
  expect(View.isLoaded()).toBe(true);
});

test("a preloaded view renders at once, without suspending, and shares concurrent preloads", async () => {
  const load = vi.fn(() => Promise.resolve(Greeting));
  const View = lazyView(load);
  expect(View.isLoaded()).toBe(false);
  await Promise.all([View.preload(), View.preload()]);
  expect(load).toHaveBeenCalledTimes(1);
  expect(View.isLoaded()).toBe(true);
  render(<View name="Ada" />);
  expect(screen.getByText("Hello Ada")).toBeTruthy();
});

test("a view whose module fails to load says so in its place", async () => {
  const View = lazyView<{ name: string }>(() =>
    Promise.reject(new Error("Failed to fetch dynamically imported module")),
  );
  render(<View name="Ada" />);
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Couldn't load this view",
  );
});
