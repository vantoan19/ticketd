import { installPreviewMotion } from "./preview-settings";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { TokenBrowser } from "./TokenBrowser";
afterEach(cleanup);

// Vitest stubs CSS imports in jsdom, including Vite's raw stylesheet.
vi.mock("@/styles.css?raw", async () => {
  const { readFileSync } = await import("node:fs");
  return {
    default: readFileSync(
      import.meta.dirname + "/../desktop/src/styles.css",
      "utf8",
    ),
  };
});

it("finds a production token across groups and refreshes its resolved value", async () => {
  const root = document.documentElement;
  root.style.setProperty("--spring-glide-t", "366ms");
  try {
    render(<TokenBrowser />);
    const search = screen.getByRole("searchbox", { name: "Search tokens" });
    fireEvent.change(search, { target: { value: "GLIDE-T" } });
    expect(screen.getByText("--spring-glide-t")).toBeDefined();
    expect(screen.queryByText("--foreground")).toBeNull();
    expect(await screen.findByText("366ms")).toBeDefined();
    root.style.setProperty("--spring-glide-t", "0ms");
    root.dataset.motion = "instant";
    expect(await screen.findByText("0ms")).toBeDefined();
    fireEvent.change(search, { target: { value: "zzunknown" } });
    expect(screen.getByText("No matching tokens")).toBeDefined();
  } finally {
    root.style.removeProperty("--spring-glide-t");
    delete root.dataset.motion;
  }
});

it("shows the outline tokens and omits the legacy focus shadow", () => {
  render(<TokenBrowser />);
  const search = screen.getByRole("searchbox", { name: "Search tokens" });
  fireEvent.change(search, { target: { value: "focus" } });
  expect(screen.getByText("--focus-outline-width")).toBeDefined();
  expect(screen.getByText("--input-focus")).toBeDefined();
  expect(screen.queryByText("--focus-ring")).toBeNull();
});

it(
  "updates a motion token when the preview switches to reduced and back to system without a theme change",
  { timeout: 30000 },
  async () => {
    const desktop = document.createElement("style");
    desktop.textContent =
      ":root { --spring-glide-t: 366ms; } @media (prefers-reduced-motion: reduce) { :root { --spring-glide-t: 0ms; } }";
    document.head.append(desktop);
    try {
      render(<TokenBrowser />);
      fireEvent.change(
        screen.getByRole("searchbox", { name: "Search tokens" }),
        { target: { value: "GLIDE-T" } },
      );
      expect(await screen.findByText("366ms")).toBeDefined();
      const reset = installPreviewMotion("reduced");
      try {
        expect(await screen.findByText("0ms")).toBeDefined();
      } finally {
        reset?.();
      }
      expect(await screen.findByText("366ms")).toBeDefined();
    } finally {
      desktop.remove();
    }
  },
);
