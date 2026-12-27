// @vitest-environment jsdom
import { cleanup, render } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, it, vi } from "vitest";
import type { Discussion } from "@/lib/api/discussions";
import { useMarks } from "./marks";

const items = [
  {
    resolved_at: null,
    anchor: { quote: "retried", prefix: "", suffix: "" },
    anchor_state: { state: "attached", occurrence: 0 },
  },
] as unknown as Discussion[];

function Body({ text }: { text: string }) {
  const [body, setBody] = useState<HTMLDivElement | null>(null);
  useMarks(body, items, () => body);
  return <div ref={setBody}>{text}</div>;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("keeps another open Document's marks when one closes", () => {
  const registry = new Map<string, Set<Range>>();
  vi.stubGlobal("CSS", { highlights: registry });
  vi.stubGlobal(
    "Highlight",
    class extends Set<Range> {
      constructor(...ranges: Range[]) {
        super(ranges);
      }
    },
  );
  const painted = () =>
    [...(registry.get("document-discussion") ?? [])].map(String);
  render(<Body text="retried once" />);
  const second = render(<Body text="retried twice" />);
  expect(painted()).toEqual(["retried", "retried"]);
  second.unmount();
  expect(painted()).toEqual(["retried"]);
});
