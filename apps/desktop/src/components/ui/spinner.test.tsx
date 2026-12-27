// @vitest-environment jsdom
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { Spinner } from "@/components/ui/spinner";

afterEach(cleanup);

it("renders a turning box around the loader ring at 14px by default", () => {
  const { container } = render(<Spinner />);
  const box = container.querySelector('[data-slot="spinner"]');
  expect(box?.tagName).toBe("SPAN");
  expect(box?.classList.contains("ui-spin")).toBe(true);
  expect(box?.getAttribute("aria-hidden")).toBe("true");
  const svg = box?.querySelector("svg");
  expect(svg).not.toBeNull();
  expect(svg?.classList.contains("ui-spin")).toBe(false);
  expect(svg?.classList.contains("lucide-loader-circle")).toBe(true);
  expect(svg?.getAttribute("width")).toBe("14");
  expect(svg?.getAttribute("height")).toBe("14");
});

it("forwards size and attributes to the inner SVG while keeping the outer box turning", () => {
  const { container } = render(<Spinner size={20} data-icon="inline-start" />);
  const box = container.querySelector('[data-slot="spinner"]');
  expect(box?.classList.contains("ui-spin")).toBe(true);
  const svg = box?.querySelector("svg");
  expect(svg?.getAttribute("width")).toBe("20");
  expect(svg?.getAttribute("height")).toBe("20");
  expect(svg?.getAttribute("data-icon")).toBe("inline-start");
});
