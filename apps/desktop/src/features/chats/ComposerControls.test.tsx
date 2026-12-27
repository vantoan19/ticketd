// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { createRef } from "react";
import { afterEach, expect, onTestFinished, test, vi } from "vitest";
import {
  ComposerControls,
  HarnessPicker,
  NewChatControls,
} from "@/features/chats/ComposerControls";
import { ProblemNotice } from "@/features/chats/ChatDetail";

afterEach(() => {
  vi.useRealTimers();
  cleanup();
});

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

test("with no model reported, the trigger names the harness and the effort, and never says Default", () => {
  const trigger = picker(
    [{ id: "default", label: "Default (recommended)" }],
    "default",
  );
  expect(trigger.getAttribute("aria-label")).toBe("Claude Code, effort Medium");
  expect(trigger.textContent).toBe("Claude CodeMedium");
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
  expect(picker([], null).textContent).toBe("Claude CodeMedium");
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

test("the effort's word yields at 719px before Permissions drops its label at 510px, keeping the model name readable at 1280px", () => {
  const permission = hiddenBelow(".chat-permission-label");
  const word = hiddenBelow(".chat-control-effort");
  expect(word).toBe(719);
  expect(word).toBeGreaterThan(permission ?? 0);
  expect(permission).toBe(510);
  expect(css).toMatch(
    /\.chat-controls > \[data-control="permission"\]\s*\{[^}]*flex:\s*none;/,
  );
  const label = /\.chat-control-label\s*\{([^}]*)\}/.exec(css)?.[1] ?? "";
  const effortRule = /\.chat-control-effort\s*\{([^}]*)\}/.exec(css)?.[1] ?? "";
  const labelShrink = Number(
    /flex:\s*0\s+(\d+)\s+auto;/.exec(label)?.[1] ?? NaN,
  );
  const effortShrink = Number(
    /flex:\s*0\s+(\d+)\s+auto;/.exec(effortRule)?.[1] ?? NaN,
  );
  expect(effortRule).not.toMatch(/flex:\s*none;/);
  expect(labelShrink).toBe(1);
  expect(effortShrink).toBeGreaterThan(labelShrink);
});

test("the effort's word stands alone above 719px and gives way to its bars at 719px", () => {
  expect(css).toMatch(
    /:has\(\.chat-control-effort:not\(:empty\)\) > \.effort-glyph \{\s*display: none;/,
  );
  const narrow = /@container \(max-width: 719px\) \{([\s\S]*?\n)\}\n/.exec(css);
  expect(narrow?.[1]).toMatch(/\.effort-glyph \{\s*display: block;/);
  expect(narrow?.[1]).toMatch(/\.chat-control-effort \{\s*display: none;/);
  expect(css).toMatch(
    /:where\(\[data-width~="max-719"\]\)\s*\[data-control="model"\]:has\(\.chat-control-effort:not\(:empty\)\)\s*>\s*\.effort-glyph\s*\{\s*display:\s*block;/,
  );
  expect(css).toMatch(
    /:where\(\[data-width~="max-719"\]\)\s*\[data-control\]\s*\.chat-control-effort\s*\{\s*display:\s*none;/,
  );
});

test("model and permission triggers render with compact-caption sizing", () => {
  render(
    <ComposerControls
      chat={
        {
          id: "c1",
          harness: { id: "claude-code", name: "Claude Code" },
          settings: {
            model: {
              current: "opus-4.6",
              changeable: true,
              options: [
                {
                  id: "opus-4.6",
                  label: "Opus 4.6",
                  is_default: true,
                  allowed: true,
                },
              ],
            },
            effort: {
              current: "high",
              changeable: true,
              options: efforts,
            },
            permission: {
              current: "ask",
              changeable: true,
              options: [
                {
                  id: "ask",
                  label: "Ask before edits",
                  is_default: true,
                  allowed: true,
                  permission: "ask",
                },
              ],
            },
          },
        } as never
      }
      inputRef={createRef<HTMLTextAreaElement>()}
      openers={{
        model: createRef<(() => void) | null>(),
        permission: createRef<(() => void) | null>(),
      }}
      onChange={vi.fn()}
    />,
  );
  const model = document.querySelector('[data-control="model"]')!;
  const permission = document.querySelector('[data-control="permission"]')!;
  expect(model.getAttribute("data-size")).toBe("compact-caption");
  expect(permission.getAttribute("data-size")).toBe("compact-caption");
  expect(model.querySelector(".effort-glyph")).toBeTruthy();
  expect(model.querySelector(".chat-control-effort")?.textContent).toBe("High");
});

function permissionControls(onChange: () => void) {
  return (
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
    />
  );
}

test("PermissionPicker gives every permission mode a leading icon and marks the active choice", async () => {
  const onChange = vi.fn();
  render(permissionControls(onChange));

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
  // Full access asks first, and names who gets it.
  fireEvent.click(items[1]!);
  const ask = await screen.findByRole("alertdialog", {
    name: "Allow full access?",
  });
  expect(ask.textContent).toContain(
    "Claude Code could change files and run commands without asking",
  );
  expect(onChange).not.toHaveBeenCalled();

  // Back returns to the menu, with nothing changed.
  fireEvent.click(within(ask).getByRole("button", { name: "Back" }));
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: /^Full access/ }),
  );
  expect(onChange).not.toHaveBeenCalled();
  fireEvent.click(
    await screen.findByRole("button", { name: "Allow full access" }),
  );
  expect(onChange).toHaveBeenCalledExactlyOnceWith("permission", "full");
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
});

test("closing the Full access question changes nothing", async () => {
  const onChange = vi.fn();
  render(permissionControls(onChange));
  fireEvent.keyDown(
    screen.getByRole("button", { name: "Permissions: Ask before edits" }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: /^Full access/ }),
  );
  const ask = await screen.findByRole("alertdialog");
  fireEvent.click(within(ask).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  expect(onChange).not.toHaveBeenCalled();
});

test.each([false, true])(
  "an unready harness shows its warning dot and can be selected at either picker size (compact=%s)",
  (compact) => {
    const matchMedia = window.matchMedia.bind(window);
    const media = vi
      .spyOn(window, "matchMedia")
      .mockImplementation((query) => ({
        ...matchMedia(query),
        matches: compact && query.includes("max-height: 500px"),
      }));
    onTestFinished(() => {
      media.mockRestore();
    });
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
    expect(dot?.style.width).toBe("var(--status-dot-size, 6px)");
    expect(dot?.style.height).toBe("var(--status-dot-size, 6px)");

    expect(
      claudeTab.querySelector(
        '[data-slot="status-dot"][data-tone="attention"]',
      ),
    ).toBeNull();

    if (compact) {
      expect(tabs.getAttribute("aria-orientation")).toBe("vertical");
      claudeTab.focus();
      fireEvent.keyDown(claudeTab, { key: "ArrowDown" });
      expect(document.activeElement).toBe(codexTab);
    } else {
      fireEvent.click(codexTab);
    }
    expect(screen.getByRole("tabpanel").textContent).toContain(
      "Sign in required for codex",
    );
    const dialog = screen.getByRole("dialog", { name: "Harness and model" });
    expect(dialog.getAttribute("data-variant")).toBe("form-footer");
  },
);

test("ProblemNotice renders .harness-cmd-box when flat with a command and omits duplicate leading Copy command", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.assign(navigator, { clipboard: { writeText } });

  render(
    <ProblemNotice
      flat
      harness="Codex"
      problem={{
        kind: "not_signed_in",
        title: "Codex isn't signed in",
        blocks_send: true,
        command: "codex login",
      }}
      onAction={() => {}}
    />,
  );

  const alert = screen.getByRole("alert");
  const cmdBox = alert.querySelector(".harness-cmd-box");
  expect(cmdBox).not.toBeNull();
  expect(cmdBox?.querySelector("code")?.textContent).toBe("codex login");

  const copyButtons = within(alert).getAllByRole("button", {
    name: "Copy command",
  });
  expect(copyButtons).toHaveLength(1);
  expect(
    within(cmdBox as HTMLElement).getByRole("button", { name: "Copy command" }),
  ).toBe(copyButtons[0]);
  const actionsLeading = alert.querySelector(
    '[data-slot="alert-actions-leading"]',
  );
  expect(actionsLeading).toBeNull();

  fireEvent.click(copyButtons[0]!);
  await act(async () => {});
  expect(writeText).toHaveBeenCalledWith("codex login");
  expect(
    within(cmdBox as HTMLElement).getByRole("button", { name: "Copied" }),
  ).toBeTruthy();

  const rolesCss = readFileSync(
    join(__dirname, "../../components/ui/surface-roles/chats-chats.css"),
    "utf8",
  );
  expect(rolesCss).toContain(".harness-cmd-box");
  expect(rolesCss).toContain("var(--recessed)");
  expect(rolesCss).toContain("var(--radius-card)");
  expect(rolesCss).toContain("var(--font-mono)");
  expect(rolesCss).toContain("var(--text-caption)");
});

test("HarnessPicker CSS keeps Variant D padding, full-bleed hairlines, and transparent footer", () => {
  expect(css).toMatch(/\.chat-picker-search\s*\{[^}]*padding:\s*0 8px 0 12px/);
  expect(css).toMatch(/\.chat-picker-rail\s*\{[^}]*width:\s*44px/);
  expect(css).toMatch(/\.chat-picker-models\s*\{[^}]*padding:\s*6px/);
  expect(css).toMatch(/\.chat-picker-effort\s*\{[^}]*padding:\s*0 12px/);
  expect(css).toMatch(/\.chat-picker-footer\s*\{[^}]*padding:\s*4px 12px/);
  expect(css).not.toMatch(
    /\.chat-picker-body > \[data-slot="alert"\]\s*\{\s*padding-inline:\s*0/,
  );

  const rolesCss = readFileSync(
    join(__dirname, "../../components/ui/surface-roles/chats-chats.css"),
    "utf8",
  );
  expect(rolesCss).toMatch(
    /\.chat-picker-footer\s*\{[^}]*background:\s*transparent/,
  );
  expect(rolesCss).not.toMatch(/\.chat-picker-footer\s*\{[^}]*--footer-band/);
});

test("EffortSlider supports keyboard stepping, pointer clicks, and disabled empty tracks", () => {
  const onEffort = vi.fn();
  const { rerender } = render(
    <HarnessPicker
      harnesses={[{ id: "claude-code", name: "Claude Code", ready: true }]}
      harnessId="claude-code"
      locked
      models={[
        { id: "opus", label: "Opus 5.6", is_default: true, allowed: true },
      ]}
      model="opus"
      efforts={efforts}
      effort="medium"
      onModel={() => {}}
      onEffort={onEffort}
      changeable
      inputRef={createRef<HTMLTextAreaElement>()}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: /^Claude Code/ }));
  const slider = screen.getByRole("slider", { name: "Effort" });
  expect(slider.getAttribute("aria-valuetext")).toBe("Medium");

  fireEvent.keyDown(slider, { key: "ArrowRight" });
  expect(onEffort).toHaveBeenLastCalledWith("high");
  fireEvent.keyDown(slider, { key: "ArrowLeft" });
  expect(onEffort).toHaveBeenLastCalledWith("low");
  fireEvent.keyDown(slider, { key: "ArrowUp" });
  expect(onEffort).toHaveBeenLastCalledWith("high");
  fireEvent.keyDown(slider, { key: "ArrowDown" });
  expect(onEffort).toHaveBeenLastCalledWith("low");
  fireEvent.keyDown(slider, { key: "Home" });
  expect(onEffort).toHaveBeenLastCalledWith("low");
  fireEvent.keyDown(slider, { key: "End" });
  expect(onEffort).toHaveBeenLastCalledWith("high");

  vi.spyOn(slider, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 216, 28),
  );
  fireEvent.pointerDown(slider, { button: 0, clientX: 210, pointerId: 1 });
  expect(onEffort).toHaveBeenLastCalledWith("high");
  fireEvent.pointerUp(slider, { pointerId: 1 });

  rerender(
    <HarnessPicker
      harnesses={[{ id: "claude-code", name: "Claude Code", ready: true }]}
      harnessId="claude-code"
      locked
      models={[
        { id: "haiku", label: "Haiku 4.5", is_default: true, allowed: true },
      ]}
      model="haiku"
      efforts={[]}
      effort={null}
      onModel={() => {}}
      onEffort={onEffort}
      changeable
      inputRef={createRef<HTMLTextAreaElement>()}
    />,
  );
  const disabledSlider = screen.getByRole("slider", { name: "Effort" });
  expect(disabledSlider.getAttribute("aria-disabled")).toBe("true");
  expect(disabledSlider.getAttribute("aria-valuemin")).toBe("0");
  expect(disabledSlider.getAttribute("aria-valuemax")).toBe("0");
  expect(disabledSlider.getAttribute("aria-valuenow")).toBe("0");
  expect(disabledSlider.getAttribute("aria-valuetext")).toBe(
    "No effort levels",
  );
});

test("HarnessPicker filters across harnesses, highlights matches, dims non-matching tabs, preserves search focus, and clears empty results", () => {
  const onSelectHarnessModel = vi.fn();
  const catalogsByHarness = new Map([
    [
      "codex",
      {
        harness_id: "codex",
        models: [
          {
            id: "gpt-5.5-codex",
            label: "GPT-5.5 Codex",
            is_default: true,
            allowed: true,
            efforts: [],
          },
        ],
      },
    ],
  ]);
  render(
    <HarnessPicker
      harnesses={[
        { id: "claude-code", name: "Claude Code", ready: true },
        { id: "codex", name: "Codex", ready: true },
        { id: "antigravity", name: "Antigravity", ready: true },
      ]}
      harnessId="claude-code"
      locked={false}
      models={[
        { id: "opus", label: "Opus 5.6", is_default: true, allowed: true },
        { id: "sonnet", label: "Sonnet 5.6", is_default: false, allowed: true },
      ]}
      model="opus"
      efforts={efforts}
      effort="medium"
      onModel={() => {}}
      onEffort={() => {}}
      onHarness={() => {}}
      catalogsByHarness={catalogsByHarness}
      onSelectHarnessModel={onSelectHarnessModel}
      changeable
      inputRef={createRef<HTMLTextAreaElement>()}
    />,
  );

  fireEvent.click(screen.getByRole("button", { name: /^Claude Code/ }));
  const search = screen.getByRole("textbox", { name: "Search models" });
  expect(document.activeElement).toBe(search);

  // Clicking a rail tab prevents mousedown focus steal so search stays focused.
  const codexTab = screen.getByRole("tab", { name: "Codex" });
  const panel = screen.getByRole("tabpanel");
  expect(codexTab.getAttribute("aria-controls")).toBe(panel.id);
  expect(panel.getAttribute("aria-labelledby")).toBeTruthy();
  const mousedown = new MouseEvent("mousedown", {
    bubbles: true,
    cancelable: true,
  });
  codexTab.dispatchEvent(mousedown);
  expect(mousedown.defaultPrevented).toBe(true);

  fireEvent.change(search, { target: { value: "gpt" } });
  expect(codexTab.querySelector(".chat-picker-rail-match-dot")).not.toBeNull();
  const agyTab = screen.getByRole("tab", { name: "Antigravity" });
  expect(agyTab.hasAttribute("data-dim")).toBe(true);
  const hit = screen.getByRole("radio", { name: /GPT-5\.5 Codex.*Codex/ });
  expect(hit.querySelector("strong")?.textContent).toMatch(/gpt/i);
  fireEvent.click(hit);
  expect(onSelectHarnessModel).toHaveBeenCalledWith("codex", "gpt-5.5-codex");

  fireEvent.change(search, { target: { value: "no-such-model" } });
  expect(screen.getByText("No matches")).toBeTruthy();
  fireEvent.click(
    within(screen.getByRole("tabpanel")).getByRole("button", {
      name: "Clear search",
    }),
  );
  expect((search as HTMLInputElement).value).toBe("");
  expect(document.activeElement).toBe(search);
});

test("HarnessPicker shows stale cold-paint copy, warning/limit trigger badges, and closes when opening Usage", () => {
  const onViewUsage = vi.fn();
  const onModel = vi.fn();
  const inputRef = createRef<HTMLTextAreaElement>();
  const { rerender } = render(
    <>
      <textarea ref={inputRef} aria-label="Composer message" />
      <HarnessPicker
        harnesses={[{ id: "claude-code", name: "Claude Code", ready: true }]}
        harnessId="claude-code"
        locked={false}
        models={[
          { id: "opus", label: "Opus 5.6", is_default: true, allowed: true },
          {
            id: "sonnet",
            label: "Sonnet 5.6",
            is_default: false,
            allowed: true,
          },
        ]}
        model="opus"
        efforts={efforts}
        effort="medium"
        onModel={onModel}
        onEffort={() => {}}
        changeable
        stale
        catalogVersion="1.6"
        onRefresh={() => {}}
        inputRef={inputRef}
      />
    </>,
  );
  fireEvent.click(screen.getByRole("button", { name: /^Claude Code/ }));
  expect(
    screen.getByText("Confirming models… cached snapshot ready"),
  ).toBeTruthy();
  expect(screen.getByText("v1.6")).toBeTruthy();
  expect(
    screen
      .getByRole("button", { name: "Refresh models" })
      .querySelector(".ui-spin"),
  ).not.toBeNull();
  // Model selection stays non-blocking while stale confirming runs.
  fireEvent.click(screen.getByRole("radio", { name: "Sonnet 5.6" }));
  expect(onModel).toHaveBeenCalledWith("sonnet");

  rerender(
    <>
      <textarea ref={inputRef} aria-label="Composer message" />
      <HarnessPicker
        harnesses={[{ id: "claude-code", name: "Claude Code", ready: true }]}
        harnessId="claude-code"
        locked={false}
        models={[
          { id: "opus", label: "Opus 5.6", is_default: true, allowed: true },
        ]}
        model="opus"
        efforts={efforts}
        effort="medium"
        onModel={onModel}
        onEffort={() => {}}
        changeable
        usageSummary={{
          tone: "warning",
          stripText: "16% left · Resets at 18:00",
          triggerBadge: "16%",
          srText: "16% left on 5h window",
        }}
        onViewUsage={onViewUsage}
        inputRef={inputRef}
      />
    </>,
  );
  const trigger = screen.getByRole("button", {
    name: "Claude Code, model Opus 5.6, effort Medium",
  });
  const warnDescId = trigger.getAttribute("aria-describedby");
  expect(warnDescId).toBeTruthy();
  expect(document.getElementById(warnDescId!)?.textContent).toContain(
    "16% left on 5h window",
  );
  expect(trigger.querySelector(".chat-control-usage")?.textContent).toBe("16%");
  expect(
    screen
      .getByText("16% left · Resets at 18:00")
      .closest(".chat-picker-footer-text")
      ?.getAttribute("data-tone"),
  ).toBe("warning");
  const focusSpy = vi.spyOn(inputRef.current!, "focus");
  fireEvent.click(screen.getByRole("button", { name: "Usage" }));
  expect(onViewUsage).toHaveBeenCalledTimes(1);
  expect(
    screen.queryByRole("dialog", { name: "Harness and model" }),
  ).toBeNull();
  expect(focusSpy).not.toHaveBeenCalled();

  rerender(
    <>
      <textarea ref={inputRef} aria-label="Composer message" />
      <HarnessPicker
        harnesses={[{ id: "claude-code", name: "Claude Code", ready: true }]}
        harnessId="claude-code"
        locked
        models={[
          { id: "opus", label: "Opus 5.6", is_default: true, allowed: true },
        ]}
        model="opus"
        efforts={efforts}
        effort="medium"
        onModel={onModel}
        onEffort={() => {}}
        changeable
        usageSummary={{
          tone: "limit",
          stripText: "Limit reached · Resets at 18:00",
          triggerBadge: "Limit",
          srText: "Limit reached on 5h window",
        }}
        inputRef={inputRef}
      />
    </>,
  );
  const limitTrigger = screen.getByRole("button", {
    name: "Claude Code, model Opus 5.6, effort Medium",
  });
  const limitDescId = limitTrigger.getAttribute("aria-describedby");
  expect(limitDescId).toBeTruthy();
  expect(document.getElementById(limitDescId!)?.textContent).toContain(
    "Limit reached on 5h window",
  );
  expect(
    limitTrigger.querySelector('.chat-control-usage[data-tone="limit"]')
      ?.textContent,
  ).toBe("Limit");
  fireEvent.click(limitTrigger);
  expect(screen.queryByRole("tablist", { name: "Harness" })).toBeNull();
  expect(screen.queryByRole("tabpanel")).toBeNull();
  expect(screen.getByPlaceholderText("Search models…")).toBeTruthy();
  expect(
    screen
      .getByText("Limit reached · Resets at 18:00")
      .closest(".chat-picker-footer-text")
      ?.getAttribute("data-tone"),
  ).toBe("limit");
});

test("a picker sign-in notice keeps recovery actions outside its scrollable command and instructions", () => {
  const onAction = vi.fn();
  render(
    <ProblemNotice
      flat
      inPicker
      harness="Codex"
      problem={{
        kind: "not_signed_in",
        title: "Codex isn't signed in",
        blocks_send: true,
        command: "codex login",
      }}
      onAction={onAction}
    />,
  );

  const notice = screen.getByRole("alert");
  const content = notice.querySelector<HTMLElement>(
    ".chat-harness-notice-content",
  )!;
  expect(
    within(content).getByRole("button", { name: "Copy command" }),
  ).toBeTruthy();
  const check = within(notice).getByRole("button", { name: "Check again" });
  expect(content.contains(check)).toBe(false);
  fireEvent.click(check);
  expect(onAction).toHaveBeenCalledWith("check");
});

test("NewChatControls holds slot geometry inside 300 ms without skeleton fill and shows Checking harnesses at 300 ms", () => {
  vi.useFakeTimers();
  render(
    <NewChatControls
      harnesses={[]}
      harnessId={null}
      onHarness={() => {}}
      options={undefined}
      pick={{ model: null, effort: null, permission: null }}
      onPick={() => {}}
      notice={() => null}
      inputRef={createRef<HTMLTextAreaElement>()}
      openers={{
        model: createRef<(() => void) | null>(),
        permission: createRef<(() => void) | null>(),
      }}
    />,
  );

  const button = screen.getByRole("button", {
    name: "Checking which harnesses are installed…",
  });
  expect(button.querySelector(".chat-control-mark")).not.toBeNull();
  expect(button.querySelector(".chat-control-skeleton")).not.toBeNull();
  expect(button.querySelector(".chat-skeleton")).toBeNull();
  expect(screen.queryByText("Checking harnesses…")).toBeNull();

  act(() => vi.advanceTimersByTime(299));
  expect(button.querySelector(".chat-skeleton")).toBeNull();
  expect(screen.queryByText("Checking harnesses…")).toBeNull();

  act(() => vi.advanceTimersByTime(1));
  expect(screen.getByText("Checking harnesses…")).toBeTruthy();
});

test.each([
  {
    status: "not_signed_in" as const,
    word: "Not signed in",
    expected: "Local sign-in required",
  },
  {
    status: "not_installed" as const,
    word: "Not installed",
    expected: "Not installed",
  },
  {
    status: "incompatible" as const,
    word: "Update required",
    expected: "Update required",
  },
  {
    status: "unavailable" as const,
    word: "Unavailable",
    expected: "Unavailable",
  },
])(
  "unready footer copy reflects $status rather than hardcoding sign-in",
  ({ status, word, expected }) => {
    render(
      <HarnessPicker
        harnesses={[
          {
            id: "codex",
            name: "Codex",
            status,
            word,
            ready: false,
          },
        ]}
        harnessId="codex"
        locked={false}
        onHarness={() => {}}
        models={[]}
        model={null}
        efforts={[]}
        effort={null}
        onModel={() => {}}
        onEffort={() => {}}
        changeable={false}
        notice={() => <p>Notice body</p>}
        inputRef={createRef<HTMLTextAreaElement>()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: `Codex, ${word}` }));
    const footer = document.querySelector(".chat-picker-footer-text");
    expect(footer?.textContent).toBe(expected);
  },
);
