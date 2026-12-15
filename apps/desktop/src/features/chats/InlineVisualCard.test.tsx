// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { InlineVisualCard } from "./InlineVisualCard";

afterEach(() => {
  cleanup();
});

test("renders Zod-validated KPI & bar chart views with SVG >= 12px text and host-confirmed Send to Chat", () => {
  const onSendToChat = vi.fn();
  const payload = JSON.stringify({
    title: "Latency Breakdown",
    subtitle: "Last 24h turn timings",
    views: [
      {
        id: "p95",
        label: "P95",
        kpis: [
          { label: "Median", value: "420 ms", delta: "-8%", tone: "positive" },
          { label: "Queue", value: "64 ms" },
        ],
        bars: [
          { label: "Read", value: 180, display: "180ms", tone: "accent" },
          { label: "Plan", value: 420, display: "420ms", tone: "positive" },
        ],
        prompt: "Inspect why Plan P95 is 420ms.",
        actionLabel: "Ask about P95",
      },
      {
        id: "errors",
        label: "Errors",
        kpis: [{ label: "Retries", value: "3", delta: "+1", tone: "caution" }],
        bars: [{ label: "Timeout", value: 3, display: "3" }],
        prompt: "Review the 3 timeout retries.",
      },
    ],
  });

  const { container } = render(
    <InlineVisualCard source={payload} onSendToChat={onSendToChat} />,
  );

  expect(container.querySelector(".rich-card")).not.toBeNull();
  expect(screen.getByText("Latency Breakdown")).toBeTruthy();
  expect(screen.getByText("Last 24h turn timings")).toBeTruthy();
  expect(screen.getByText("Median")).toBeTruthy();
  expect(screen.getByText("420 ms")).toBeTruthy();
  expect(screen.getByText("−8%")).toBeTruthy();

  const p95Tab = screen.getByRole("button", { name: "P95" });
  const errorsTab = screen.getByRole("button", { name: "Errors" });
  expect(p95Tab.getAttribute("aria-pressed")).toBe("true");
  expect(errorsTab.getAttribute("aria-pressed")).toBe("false");

  const svgTexts = [...container.querySelectorAll("svg text")];
  expect(svgTexts.length).toBeGreaterThanOrEqual(4);
  for (const node of svgTexts) {
    const size = Number(node.getAttribute("font-size"));
    expect(size).toBeGreaterThanOrEqual(12);
  }

  fireEvent.click(errorsTab);
  expect(errorsTab.getAttribute("aria-pressed")).toBe("true");
  expect(p95Tab.getAttribute("aria-pressed")).toBe("false");
  expect(screen.getByText("Retries")).toBeTruthy();
  expect(screen.getByText("Timeout")).toBeTruthy();

  expect(onSendToChat).not.toHaveBeenCalled();
  const sendBtn = screen.getByRole("button", { name: "Send to Chat" });
  fireEvent.click(sendBtn);
  expect(onSendToChat).toHaveBeenCalledExactlyOnceWith(
    "Review the 3 timeout retries.",
    "Latency Breakdown",
  );

  fireEvent.click(p95Tab);
  fireEvent.click(screen.getByRole("button", { name: "Ask about P95" }));
  expect(onSendToChat).toHaveBeenLastCalledWith(
    "Inspect why Plan P95 is 420ms.",
    "Latency Breakdown",
  );
});

test("renders HTML/SVG snapshot payload inside StaticHtmlStage sandbox with Send to Chat and Preview", () => {
  const onSendToChat = vi.fn();
  const onOpenPreview = vi.fn();
  const htmlSnapshot = JSON.stringify({
    kind: "html",
    title: "Coverage Heatmap",
    subtitle: "Generated artifact",
    html: '<div onclick="alert(1)">Coverage 94%</div><script>window.top.location="bad"</script>',
    prompt: "Drill into uncovered branches in Coverage Heatmap.",
  });

  render(
    <InlineVisualCard
      source={htmlSnapshot}
      onSendToChat={onSendToChat}
      onOpenPreview={onOpenPreview}
    />,
  );

  expect(screen.getByText("Coverage Heatmap")).toBeTruthy();
  const frame = document.querySelector("iframe");
  expect(frame).not.toBeNull();
  expect(frame?.getAttribute("sandbox")).toBe("");
  expect(frame?.getAttribute("referrerpolicy")).toBe("no-referrer");
  const srcdoc = frame?.getAttribute("srcdoc") ?? "";
  expect(srcdoc).toContain("Coverage 94%");
  expect(srcdoc).not.toContain("<script");
  expect(srcdoc).not.toContain("onclick");

  fireEvent.click(screen.getByRole("button", { name: "Open in Preview" }));
  expect(onOpenPreview).toHaveBeenCalledExactlyOnceWith(
    htmlSnapshot,
    "Coverage Heatmap",
  );

  fireEvent.click(screen.getByRole("button", { name: "Send to Chat" }));
  expect(onSendToChat).toHaveBeenCalledExactlyOnceWith(
    "Drill into uncovered branches in Coverage Heatmap.",
    "Coverage Heatmap",
  );
});

test("renders raw <svg> fenced visual snapshot inside sandboxed StaticHtmlStage", () => {
  const onSendToChat = vi.fn();
  const rawSvg =
    '<svg viewBox="0 0 120 40" xmlns="http://www.w3.org/2000/svg"><text x="4" y="20" font-size="12">OK</text></svg>';

  render(<InlineVisualCard source={rawSvg} onSendToChat={onSendToChat} />);

  const frame = document.querySelector("iframe");
  expect(frame).not.toBeNull();
  expect(frame?.getAttribute("sandbox")).toBe("");
  expect(frame?.getAttribute("srcdoc")).toContain("<svg");
  expect(screen.getByRole("region", { name: "SVG Visual" })).toBeTruthy();
  expect(screen.queryByText("SVG Visual")).toBeNull();
  expect(screen.queryByText('Follow up on "SVG Visual"')).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Send to Chat" }));
  expect(onSendToChat).toHaveBeenCalledExactlyOnceWith(
    'Follow up on "SVG Visual"',
    "SVG Visual",
  );
});

test("falls back safely to code block with concise error note on malformed JSON without throwing", () => {
  const malformed = "{ not: valid json";
  const { container } = render(<InlineVisualCard source={malformed} />);

  expect(screen.getByRole("alert").textContent).toContain("visual");
  expect(container.querySelector("pre code")?.textContent).toContain(
    "{ not: valid json",
  );
});

test("visual card CSS keeps >= 12px text floor and no weight >= 600 on < 15px chrome", () => {
  const rolesCss = readFileSync(
    join(__dirname, "../../components/ui/surface-roles/chats-rich-blocks.css"),
    "utf8",
  );
  expect(rolesCss).toContain(".rich-card");
  expect(rolesCss).toContain(".rich-chart-track");
  expect(rolesCss).not.toMatch(/font-weight:\s*(600|700)/);
  expect(rolesCss).not.toMatch(/font-size:\s*(?:[0-9]|10|11)px/);
});
