// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { createRef, useRef } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  type HarnessOptions,
} from "@/features/chats/client";
import {
  ComposerControls,
  NewChatControls,
} from "@/features/chats/ComposerControls";
import {
  NO_PICK,
  effortsOf,
  modelOf,
  offeredPick,
  pickTargetKey,
  rememberPick,
  rememberedPick,
  resolveNewChatSelection,
  startPick,
  useHarnessPickerShortcut,
  withModel,
} from "@/features/chats/harness-selection";
import {
  HARNESS_OPTIONS,
  createMockChatClient,
} from "@/features/chats/mock-client";

const claudeFixture = HARNESS_OPTIONS[0];
if (!claudeFixture) throw new Error("missing claude fixture");
const claude: HarnessOptions = claudeFixture;

const antigravityOptions: HarnessOptions = {
  harness_id: "antigravity",
  models: [
    {
      id: "blocked-model",
      label: "Blocked Model",
      is_default: true,
      allowed: false,
      efforts: [{ id: "low", label: "Low", is_default: true, allowed: true }],
    },
    {
      id: "gemini-3-pro",
      label: "Gemini 3 Pro",
      is_default: false,
      allowed: true,
      efforts: [
        { id: "high", label: "High", is_default: true, allowed: false },
        { id: "low", label: "Low", is_default: false, allowed: true },
        { id: "medium", label: "Medium", is_default: false, allowed: true },
      ],
    },
    {
      id: "gemini-3-flash",
      label: "Gemini 3 Flash",
      is_default: false,
      allowed: true,
      efforts: [],
    },
  ],
};

beforeEach(() => localStorage.clear());

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test("a pick is remembered per harness for the next New Chat", () => {
  rememberPick("claude-code", {
    model: "sonnet",
    effort: "high",
    permission: "acceptEdits",
  });

  expect(rememberedPick("claude-code")).toEqual({
    model: "sonnet",
    effort: "high",
    permission: "acceptEdits",
  });
  expect(rememberedPick("codex")).toEqual(NO_PICK);
});

test("target-keyed picks isolate named Codex accounts and preserve legacy System login picks", () => {
  expect(pickTargetKey("codex")).toBe("codex");
  expect(pickTargetKey("codex", null)).toBe("codex");
  expect(pickTargetKey("codex", "acct-1")).toBe("codex:acct-1");

  localStorage.setItem(
    "ticketd.chat-picks",
    JSON.stringify({
      codex: { model: "gpt-5.5", effort: "low", permission: "own" },
    }),
  );

  rememberPick(
    "codex",
    { model: "gpt-5.5-codex", effort: "high", permission: "full-access" },
    "acct-1",
  );
  rememberPick(
    "codex",
    { model: "gpt-5.5-codex", effort: "medium", permission: "own" },
    "acct-2",
  );

  expect(rememberedPick("codex")).toEqual({
    model: "gpt-5.5",
    effort: "low",
    permission: "own",
  });
  expect(rememberedPick("codex", null)).toEqual({
    model: "gpt-5.5",
    effort: "low",
    permission: "own",
  });
  expect(rememberedPick("codex", "acct-1")).toEqual({
    model: "gpt-5.5-codex",
    effort: "high",
    permission: "full-access",
  });
  expect(rememberedPick("codex", "acct-2")).toEqual({
    model: "gpt-5.5-codex",
    effort: "medium",
    permission: "own",
  });
});

test("a remembered pick the harness no longer offers falls back to its own setting", () => {
  expect(
    offeredPick(claude, {
      model: "opus-4",
      effort: "max",
      permission: "dontAsk",
    }),
  ).toEqual({ model: null, effort: "max", permission: null });
  // Max is the default model's; nothing is offered when the harness listed nothing.
  expect(offeredPick(undefined, { ...NO_PICK, model: "sonnet" })).toEqual(
    NO_PICK,
  );
});

test("choosing a model keeps the effort only when that model takes it", () => {
  const high = { model: "default", effort: "high", permission: null };
  expect(withModel(claude, high, "sonnet").effort).toBe("high");
  expect(withModel(claude, high, "haiku").effort).toBeNull();
});

test("modelOf and startPick skip disallowed defaults and expose Antigravity efforts immediately", () => {
  expect(modelOf(antigravityOptions, NO_PICK)?.id).toBe("gemini-3-pro");
  expect(effortsOf(antigravityOptions, NO_PICK).map((item) => item.id)).toEqual(
    ["high", "low", "medium"],
  );
  // Disallowed default effort ("high") is skipped rather than pre-selected.
  expect(startPick(antigravityOptions, NO_PICK)).toEqual({
    model: "gemini-3-pro",
    effort: null,
    permission: null,
  });
  expect(
    startPick(antigravityOptions, {
      model: "blocked-model",
      effort: "low",
      permission: null,
    }),
  ).toEqual({
    model: "gemini-3-pro",
    effort: "low",
    permission: null,
  });
  expect(
    startPick(antigravityOptions, {
      model: "blocked-model",
      effort: "high",
      permission: null,
    }),
  ).toEqual({
    model: "gemini-3-pro",
    effort: null,
    permission: null,
  });
  expect(
    withModel(
      antigravityOptions,
      { model: "gemini-3-pro", effort: "medium", permission: null },
      "gemini-3-flash",
    ),
  ).toEqual({ model: "gemini-3-flash", effort: null, permission: null });
});

test("resolveNewChatSelection allows non-blocking cold-paint selection and reconciles live updates", () => {
  const saved = { model: "sonnet", effort: "high", permission: "acceptEdits" };

  expect(
    resolveNewChatSelection({ catalog: undefined, pick: saved, usable: false }),
  ).toEqual({
    offered: undefined,
    optionsReady: true,
    loading: false,
    stale: false,
    pick: NO_PICK,
  });

  expect(
    resolveNewChatSelection({
      catalog: {
        options: null,
        error: null,
        stale: false,
        version: null,
        phase: "loading",
      },
      pick: saved,
      usable: true,
    }),
  ).toEqual({
    offered: undefined,
    optionsReady: false,
    loading: true,
    stale: false,
    pick: NO_PICK,
  });

  const cold = resolveNewChatSelection({
    catalog: {
      options: claude,
      error: null,
      stale: true,
      version: "1.0.0",
      phase: "loading",
    },
    pick: saved,
    usable: true,
  });
  expect(cold).toEqual({
    offered: claude,
    optionsReady: true,
    loading: false,
    stale: true,
    pick: saved,
  });

  const liveWithoutSonnet: HarnessOptions = {
    ...claude,
    models: claude.models.map((item) =>
      item.id === "sonnet" ? { ...item, allowed: false } : item,
    ),
  };
  expect(
    resolveNewChatSelection({
      catalog: {
        options: liveWithoutSonnet,
        error: null,
        stale: false,
        version: "1.0.1",
        phase: "done",
      },
      pick: cold.pick,
      usable: true,
    }),
  ).toEqual({
    offered: liveWithoutSonnet,
    optionsReady: true,
    loading: false,
    stale: false,
    pick: { model: "default", effort: "high", permission: "acceptEdits" },
  });

  expect(
    resolveNewChatSelection({
      catalog: {
        options: null,
        error: "offline",
        stale: false,
        version: null,
        phase: "done",
      },
      pick: saved,
      usable: true,
    }),
  ).toEqual({
    offered: undefined,
    optionsReady: true,
    loading: false,
    stale: false,
    pick: NO_PICK,
  });
});

function ShortcutHarness({
  id,
  active,
  hidden = false,
  inert = false,
  onOpen,
}: {
  id: string;
  active: boolean;
  hidden?: boolean;
  inert?: boolean;
  onOpen: () => void;
}) {
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  useHarnessPickerShortcut({ active, inputRef, triggerRef, onOpen });
  return (
    <form hidden={hidden || undefined} inert={inert || undefined}>
      <textarea ref={inputRef} aria-label={`${id} input`} />
      <button ref={triggerRef} type="button" aria-label={`${id} trigger`}>
        {id}
      </button>
    </form>
  );
}

test("useHarnessPickerShortcut registers one document keydown listener and targets the active focused picker", () => {
  const addSpy = vi.spyOn(document, "addEventListener");
  const removeSpy = vi.spyOn(document, "removeEventListener");
  const countKeydown = (spy: typeof addSpy) =>
    spy.mock.calls.filter(([type]) => type === "keydown").length;

  const first = vi.fn();
  const second = vi.fn();
  const inactive = vi.fn();
  const hidden = vi.fn();

  const { unmount, rerender } = render(
    <>
      <ShortcutHarness id="first" active onOpen={first} />
      <ShortcutHarness id="second" active onOpen={second} />
      <ShortcutHarness id="inactive" active={false} onOpen={inactive} />
      <ShortcutHarness id="hidden" active hidden onOpen={hidden} />
    </>,
  );

  expect(countKeydown(addSpy)).toBe(1);

  // Without focus inside either form, the most recently mounted active visible picker wins.
  fireEvent.keyDown(document, { key: "m", shiftKey: true, ctrlKey: true });
  expect(second).toHaveBeenCalledTimes(1);
  expect(first).not.toHaveBeenCalled();
  expect(inactive).not.toHaveBeenCalled();
  expect(hidden).not.toHaveBeenCalled();

  // Focusing the first picker's input directs Meta+Shift+M to it.
  screen.getByLabelText("first input").focus();
  fireEvent.keyDown(screen.getByLabelText("first input"), {
    key: "M",
    shiftKey: true,
    metaKey: true,
  });
  expect(first).toHaveBeenCalledTimes(1);
  expect(second).toHaveBeenCalledTimes(1);

  // Alt, composing, repeat, and defaultPrevented events are ignored.
  fireEvent.keyDown(screen.getByLabelText("first input"), {
    key: "m",
    shiftKey: true,
    ctrlKey: true,
    altKey: true,
  });
  fireEvent.keyDown(screen.getByLabelText("first input"), {
    key: "m",
    shiftKey: true,
    ctrlKey: true,
    isComposing: true,
  });
  fireEvent.keyDown(screen.getByLabelText("first input"), {
    key: "m",
    shiftKey: true,
    ctrlKey: true,
    repeat: true,
  });
  const prevented = new KeyboardEvent("keydown", {
    key: "m",
    shiftKey: true,
    ctrlKey: true,
    bubbles: true,
    cancelable: true,
  });
  prevented.preventDefault();
  document.dispatchEvent(prevented);
  expect(first).toHaveBeenCalledTimes(1);
  expect(second).toHaveBeenCalledTimes(1);

  // Focus on triggerRef routes to that picker over a later-mounted picker.
  screen.getByLabelText("first trigger").focus();
  fireEvent.keyDown(screen.getByLabelText("first trigger"), {
    key: "m",
    shiftKey: true,
    ctrlKey: true,
  });
  expect(first).toHaveBeenCalledTimes(2);
  expect(second).toHaveBeenCalledTimes(1);

  // Unmounting some pickers keeps the single listener attached until the last leaves.
  rerender(<ShortcutHarness id="first" active inert onOpen={first} />);
  expect(countKeydown(removeSpy)).toBe(0);
  fireEvent.keyDown(document, { key: "m", shiftKey: true, ctrlKey: true });
  expect(first).toHaveBeenCalledTimes(2);

  unmount();
  expect(countKeydown(removeSpy)).toBe(1);
});

test("useHarnessPickerShortcut skips visibility: hidden, data-single=list, and detached elements", () => {
  const hiddenByCss = vi.fn();
  const hiddenByList = vi.fn();
  const visible = vi.fn();

  function CssHidden() {
    const inputRef = useRef<HTMLTextAreaElement>(null);
    const triggerRef = useRef<HTMLButtonElement>(null);
    useHarnessPickerShortcut({
      active: true,
      inputRef,
      triggerRef,
      onOpen: hiddenByCss,
    });
    return (
      <form>
        <textarea ref={inputRef} style={{ visibility: "hidden" }} />
        <button ref={triggerRef} type="button" style={{ visibility: "hidden" }}>
          css-hidden
        </button>
      </form>
    );
  }

  function Detached() {
    const detachedInput = document.createElement("textarea");
    const detachedTrigger = document.createElement("button");
    const inputRef = useRef<HTMLTextAreaElement | null>(detachedInput);
    const triggerRef = useRef<HTMLButtonElement | null>(detachedTrigger);
    useHarnessPickerShortcut({
      active: true,
      inputRef,
      triggerRef,
      onOpen: visible,
    });
    return null;
  }

  render(
    <>
      <div data-single="list">
        <ShortcutHarness id="list-hidden" active onOpen={hiddenByList} />
      </div>
      <CssHidden />
      <Detached />
    </>,
  );

  fireEvent.keyDown(document, { key: "m", shiftKey: true, ctrlKey: true });
  expect(hiddenByCss).not.toHaveBeenCalled();
  expect(hiddenByList).not.toHaveBeenCalled();
  expect(visible).not.toHaveBeenCalled();
});

test("NewChatControls skips disallowed default effort and exposes Antigravity efforts immediately", () => {
  const pick = startPick(antigravityOptions, NO_PICK);
  render(
    <NewChatControls
      harnesses={[
        {
          id: "antigravity",
          name: "Antigravity",
          mark_id: "antigravity",
          status: "ready",
          usable: true,
        },
      ]}
      harnessId="antigravity"
      onHarness={vi.fn()}
      options={antigravityOptions}
      pick={pick}
      onPick={vi.fn()}
      notice={() => null}
      inputRef={createRef<HTMLTextAreaElement>()}
      openers={{
        model: createRef<(() => void) | null>(),
        permission: createRef<(() => void) | null>(),
      }}
    />,
  );

  const trigger = screen.getByRole("button", { name: /^Antigravity/ });
  expect(trigger.textContent).toContain("Gemini 3 Pro");
  expect(trigger.textContent).not.toContain("High");

  fireEvent.click(trigger);
  const slider = screen.getByRole("slider", { name: "Effort" });
  expect(slider.getAttribute("aria-valuetext")).toBe("Default");
  expect(slider.getAttribute("aria-valuemin")).toBe("0");
  expect(slider.getAttribute("aria-valuemax")).toBe("2");
  fireEvent.keyDown(slider, { key: "ArrowRight" });
  fireEvent.keyDown(slider, { key: "ArrowRight" });
  fireEvent.keyDown(slider, { key: "ArrowRight" });
  expect(screen.queryByRole("radio", { name: "High" })).toBeNull();
  expect(slider.getAttribute("aria-valuenow")).toBe("0");
});

test("ComposerControls renders the official HarnessMark from chat.harness.mark_id before the catalog resolves", () => {
  const client = createMockChatClient();
  client.harnessCatalog = () => new Promise(() => {});

  render(
    <ChatClientContext value={client}>
      <ComposerControls
        chat={
          {
            id: "c-agy",
            harness: {
              id: "antigravity",
              name: "Antigravity",
              mark_id: "antigravity",
            },
          } as never
        }
        inputRef={createRef<HTMLTextAreaElement>()}
        openers={{
          model: createRef<(() => void) | null>(),
          permission: createRef<(() => void) | null>(),
        }}
        onChange={vi.fn()}
      />
    </ChatClientContext>,
  );

  const mark = document.querySelector(".harness-mark");
  expect(mark).not.toBeNull();
  expect(mark?.hasAttribute("data-dim")).toBe(false);
  expect(mark?.querySelector("svg path")?.getAttribute("d")).toContain(
    "M144.248 149.062",
  );
});
