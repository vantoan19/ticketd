import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { TokenBrowser } from "./TokenBrowser";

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
