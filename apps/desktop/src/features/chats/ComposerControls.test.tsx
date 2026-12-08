// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { createRef } from "react";
import { afterEach, expect, test, vi } from "vitest";
import {
  ComposerControls,
  HarnessPicker,
} from "@/features/chats/ComposerControls";

afterEach(cleanup);

const effort = (id: string, label: string, is_default = false) => ({
  id,
  label,
  is_default,
  allowed: true,
});
const efforts = [
  effort("low", "Low"),
  effort("medium", "Medium", true),
  effort("high", "High"),
];

function picker(
  models: { id: string; label: string; runs_as?: string }[],
  model: string | null,
) {
  render(
    <HarnessPicker
      harnesses={[{ id: "claude-code", name: "Claude Code", ready: true }]}
      harnessId="claude-code"
      locked
      models={models.map((option) => ({
        ...option,
        is_default: option.id === "default",
        allowed: true,
      }))}
      model={model}
      efforts={efforts}
      effort="medium"
      onModel={() => {}}
      onEffort={() => {}}
      changeable
      inputRef={createRef<HTMLTextAreaElement>()}
    />,
  );
  return screen.getByRole("button", { name: /^Claude Code/ });
}

test("with no model reported, the trigger is the mark and the effort, and never says Default", () => {
  const trigger = picker(
    [{ id: "default", label: "Default (recommended)" }],
    "default",
  );
  expect(trigger.getAttribute("aria-label")).toBe("Claude Code, effort Medium");
  expect(trigger.textContent).toBe("Medium");
  expect(trigger.querySelector(".chat-control-label")).toBeNull();
});

test("a model the harness says it runs is named before the effort", () => {
  const trigger = picker(
    [
      {
        id: "default",
        label: "Default (recommended)",
        runs_as: "Opus 5.5",
      },
    ],
    "default",
  );
  expect(trigger.getAttribute("aria-label")).toBe(
    "Claude Code, model Opus 5.5, effort Medium",
  );
  expect(trigger.textContent).toBe("Opus 5.5Medium");
});

test("a model picked by name is named, and a harness with no models names none", () => {
  expect(
    picker([{ id: "sonnet", label: "Sonnet 5" }], "sonnet").textContent,
  ).toBe("Sonnet 5Medium");
  cleanup();
  expect(picker([], null).textContent).toBe("Medium");
});

test("the effort's bars are in the trigger beside its word, for the narrow composer to swap in", () => {
  const trigger = picker([], null);
  expect(trigger.querySelector(".effort-glyph")).not.toBeNull();
  expect(trigger.querySelector(".chat-control-effort")?.textContent).toBe(
    "Medium",
  );
});

// jsdom has no cascade or layout, so the rules that order the composer's
// give-way are read as text (DESIGN.md section 15).
const css = readFileSync(join(__dirname, "chats.css"), "utf8").replace(
  /\/\*[\s\S]*?\*\//g,
  "",
);
/** The widest composer, in px, whose container query holds a rule for `selector`. */
const hiddenBelow = (selector: string) => {
  const widths = [
    ...css.matchAll(/@container \(max-width: (\d+)px\) \{([\s\S]*?\n)\}\n/g),
  ]
    .filter((block) => (block[2] ?? "").includes(selector))
    .map((block) => Number(block[1]));
  return widths[0];
};

test("Permissions drops its label before the picker gives up the effort's word", () => {
  const permission = hiddenBelow(".chat-permission-label");
  const word = hiddenBelow(".chat-control-effort");
  expect(word).toBe(459);
  expect(permission).toBeGreaterThan(word ?? 0);
  // Measured: the longest label beside the widest effort word needs 506px, and
  // "Full access" beside "Medium" 462px; the label went at 600px, far too early.
  expect(permission).toBe(509);
});

test("the bars replace the effort's word below 460px, and show nowhere else", () => {
  expect(css).toMatch(/\[data-control\] \.effort-glyph \{\s*display: none;/);
  const narrow = /@container \(max-width: 459px\) \{([\s\S]*?\n)\}\n/.exec(css);
  expect(narrow?.[1]).toMatch(
    /\.chat-control-effort \{\s*display: none;[\s\S]*\.effort-glyph \{\s*display: block;/,
  );
});

test("PermissionPicker gives every permission mode a leading icon and marks the active choice", async () => {
  const onChange = vi.fn();
  render(
    <ComposerControls
      chat={
        {
          id: "c1",
          harness: { id: "claude-code", name: "Claude Code" },
          settings: {
            permission: {
              current: "ask",
              changeable: true,
              options: [
                {
                  id: "ask",
                  label: "Ask before edits",
                  description: "Asks before changing files",
                  is_default: true,
                  allowed: true,
                  permission: "ask",
                },
                {
                  id: "full",
                  label: "Full access",
                  description: "Runs without asking",
                  is_default: false,
                  allowed: true,
                  permission: "full_access",
                },
              ],
            },
          },
        } as never
      }
      onChange={onChange}
      inputRef={createRef<HTMLTextAreaElement>()}
      openers={{
        model: createRef<(() => void) | null>(),
        permission: createRef<(() => void) | null>(),
      }}
    />,
  );

  fireEvent.keyDown(
    screen.getByRole("button", { name: "Permissions: Ask before edits" }),
    { key: "Enter" },
  );
  await act(async () => {});

  const menu = screen.getByRole("menu");
  const items = within(menu).getAllByRole("menuitemradio");
  expect(items).toHaveLength(2);
  expect(items[0]?.getAttribute("aria-checked")).toBe("true");
  expect(items[1]?.getAttribute("aria-checked")).toBe("false");
  for (const item of items) {
    expect(item.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  }
  fireEvent.click(items[1]!);
  expect(onChange).toHaveBeenCalledWith("permission", "full");
});

test("T-UB713: unready harness tab shows a persistent 6px warning dot without clipped status prose", () => {
  render(
    <HarnessPicker
      harnesses={[
        { id: "claude-code", name: "Claude Code", ready: true },
        {
          id: "codex",
          name: "Codex",
          ready: false,
          word: "Not signed in",
        },
        {
          id: "opencode",
          name: "OpenCode",
          ready: true,
        },
      ]}
      harnessId="claude-code"
      locked={false}
      models={[]}
      model={null}
      efforts={[]}
      effort={null}
      onModel={() => {}}
      onEffort={() => {}}
      onHarness={() => {}}
      notice={(id) => <div role="status">Sign in required for {id}</div>}
      changeable
      inputRef={createRef<HTMLTextAreaElement>()}
    />,
  );

  fireEvent.click(screen.getByRole("button", { name: /^Claude Code/ }));
  const tabs = screen.getByRole("tablist", { name: "Harness" });
  const claudeTab = within(tabs).getByRole("tab", { name: "Claude Code" });
  const codexTab = within(tabs).getByRole("tab", {
    name: /Codex.*Not signed in/,
  });

  expect(codexTab.querySelector("small")).toBeNull();
  const srText = codexTab.querySelector(".sr-only");
  expect(srText?.textContent).toContain("Not signed in");

  const dot = codexTab.querySelector(
    '[data-slot="status-dot"][data-tone="attention"]',
  ) as HTMLElement | null;
  expect(dot).not.toBeNull();
  expect(dot?.getAttribute("aria-hidden")).toBe("true");
  expect(dot?.style.width).toBe("6px");
  expect(dot?.style.height).toBe("6px");

  expect(
    claudeTab.querySelector('[data-slot="status-dot"][data-tone="attention"]'),
  ).toBeNull();

  fireEvent.click(codexTab);
  expect(screen.getByRole("tabpanel").textContent).toContain(
    "Sign in required for codex",
  );
});
