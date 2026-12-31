import {
  useCallback,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  type MouseEvent as ReactMouseEvent,
  type RefObject,
} from "react";
import type { AgentBrowserInput } from "@/lib/api/bindings/AgentBrowserInput";
import type { AgentBrowserMouseButton } from "@/lib/api/bindings/AgentBrowserMouseButton";
import { pageKeys } from "./page-keys";

/** By `MouseEvent.button`. */
const BUTTONS = ["left", "middle", "right"] as const;

type Key = Extract<AgentBrowserInput, { kind: "key" }>;
type Mouse = Extract<AgentBrowserInput, { kind: "mouse" }>;

const modifiers = (event: {
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
}) =>
  (event.altKey ? 1 : 0) +
  (event.ctrlKey ? 2 : 0) +
  (event.metaKey ? 4 : 0) +
  (event.shiftKey ? 8 : 0);

/** A place as parts of the picture: 0 to 1, also when the pointer left it. */
function place(element: Element, event: { clientX: number; clientY: number }) {
  const box = element.getBoundingClientRect();
  const part = (at: number, from: number, size: number) =>
    size > 0 ? Math.min(1, Math.max(0, (at - from) / size)) : 0;
  return {
    x: part(event.clientX, box.left, box.width),
    y: part(event.clientY, box.top, box.height),
  };
}

/**
 * Lies over the picture while the person holds the page, and turns their
 * pointer and keys into input. An unseen text box holds the focus, so that
 * input methods and pasting work.
 */
export function PageInput({
  send,
  onLeave,
  takeFocusRef,
}: {
  send: (input: AgentBrowserInput) => void;
  /** F6: the one key that does not go to the page. */
  onLeave: () => void;
  /** Set when the person just took over: focus goes into the page. */
  takeFocusRef: RefObject<boolean>;
}) {
  const surface = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const keys = useRef(new Map<string, Key>());
  const buttons = useRef(new Map<AgentBrowserMouseButton, Mouse>());
  // The page keeps a clipboard of its own. After a copy there, pasting is its
  // business: the person's clipboard may still hold something else.
  const copied = useRef(false);

  const sendRef = useRef(send);
  useLayoutEffect(() => {
    sendRef.current = send;
  });

  /** Nothing stays held down once focus is gone. */
  const release = useCallback(() => {
    for (const key of keys.current.values())
      sendRef.current({
        ...key,
        down: false,
        text: null,
        repeats: false,
        modifiers: 0,
      });
    for (const press of buttons.current.values())
      sendRef.current({ ...press, action: "up", buttons: 0, modifiers: 0 });
    keys.current.clear();
    buttons.current.clear();
  }, []);

  const takeKey = useEffectEvent((event: KeyboardEvent) => {
    const down = event.type === "keydown";
    const { key, code } = event;
    // Windows' own way to close the window.
    if (key === "F4" && event.altKey) return;
    if (key === "F6") {
      event.preventDefault();
      if (down) onLeave();
      return;
    }
    if (!down) {
      const pressed = keys.current.get(code);
      if (!pressed) return;
      event.preventDefault();
      keys.current.delete(code);
      send({
        ...pressed,
        down: false,
        text: null,
        repeats: false,
        modifiers: modifiers(event),
      });
      return;
    }
    // An input method writes its text into the box, which sends it from there.
    // 231 is a letter that a program typed, as UniKey does.
    if (
      event.isComposing ||
      event.keyCode === 229 ||
      event.keyCode === 231 ||
      key === "Dead" ||
      key === "Process"
    )
      return;
    // Held since before the page had the focus, such as the Enter on "Take over".
    if (event.repeat && !keys.current.has(code)) {
      event.preventDefault();
      return;
    }
    const altGr = event.getModifierState("AltGraph");
    const command = !altGr && (event.ctrlKey || event.metaKey);
    // Pasting stays with the window: the text goes to the page, not the keys.
    if (
      !copied.current &&
      ((command && key.toLowerCase() === "v") ||
        (event.shiftKey && key === "Insert"))
    )
      return;
    if (command && ["c", "x", "insert"].includes(key.toLowerCase()))
      copied.current = true;
    event.preventDefault();
    const writes =
      key === "Enter"
        ? "\r"
        : key.length === 1 && !command && (altGr || !event.altKey)
          ? key
          : null;
    const input: Key = {
      kind: "key",
      down: true,
      key,
      code,
      text: writes,
      number: event.keyCode,
      repeats: event.repeat,
      // AltGr arrives as Ctrl and Alt, which would make it a shortcut.
      modifiers: altGr ? modifiers(event) & ~3 : modifiers(event),
    };
    keys.current.set(code, input);
    send(input);
  });

  const takeWheel = useEffectEvent((event: WheelEvent) => {
    event.preventDefault();
    const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 800 : 1;
    send({
      kind: "wheel",
      ...place(surface.current!, event),
      across: event.deltaX * unit,
      down: event.deltaY * unit,
      modifiers: modifiers(event),
    });
  });

  useEffect(() => {
    const element = surface.current!;
    const field = box.current!;
    pageKeys.set(field, takeKey);
    // React's wheel listeners are passive and cannot keep the pane still.
    element.addEventListener("wheel", takeWheel, { passive: false });
    if (takeFocusRef.current) {
      takeFocusRef.current = false;
      field.focus({ preventScroll: true });
    }
    return () => {
      pageKeys.delete(field);
      element.removeEventListener("wheel", takeWheel);
      release();
    };
  }, [release, takeFocusRef]);

  /** The mouse's Back and Forward buttons must not move ticketd. */
  function keepSideButtons(event: ReactMouseEvent) {
    if (event.button !== 3 && event.button !== 4) return;
    event.preventDefault();
    event.stopPropagation();
  }

  /** Text that no key sent: from an input method or the clipboard. */
  function flush() {
    const field = box.current!;
    const text = field.value;
    field.value = "";
    if (text) send({ kind: "text", text });
  }

  function mouse(
    action: Mouse["action"],
    event: ReactMouseEvent,
    button: AgentBrowserMouseButton,
  ): Mouse {
    const input: Mouse = {
      kind: "mouse",
      action,
      ...place(surface.current!, event),
      button,
      buttons: event.buttons,
      clicks: action === "move" ? 0 : event.detail,
      modifiers: modifiers(event),
    };
    send(input);
    return input;
  }

  return (
    <div
      ref={surface}
      className="ab-input"
      // With the pointer captured, a release outside the picture still arrives.
      onPointerDown={(event) =>
        event.currentTarget.setPointerCapture?.(event.pointerId)
      }
      onMouseDown={(event) => {
        // Focus stays in the text box.
        event.preventDefault();
        box.current!.focus({ preventScroll: true });
        const button = BUTTONS[event.button];
        if (button) buttons.current.set(button, mouse("down", event, button));
      }}
      onAuxClick={keepSideButtons}
      onMouseUp={(event) => {
        keepSideButtons(event);
        const button = BUTTONS[event.button];
        if (button && buttons.current.delete(button))
          mouse("up", event, button);
      }}
      onMouseMove={(event) =>
        mouse(
          "move",
          event,
          event.buttons & 1
            ? "left"
            : event.buttons & 2
              ? "right"
              : event.buttons & 4
                ? "middle"
                : "none",
        )
      }
      onContextMenu={(event) => event.preventDefault()}
    >
      <textarea
        ref={box}
        className="ab-keys"
        aria-label="Page, you have control. Press F6 to leave."
        autoCapitalize="off"
        autoComplete="off"
        autoCorrect="off"
        spellCheck={false}
        onBlur={() => {
          copied.current = false;
          release();
        }}
        onInput={(event) => {
          if (!(event.nativeEvent as InputEvent).isComposing) flush();
        }}
        onCompositionEnd={flush}
        onPaste={(event) => {
          event.preventDefault();
          const text = event.clipboardData.getData("text/plain");
          if (text) send({ kind: "text", text });
        }}
      />
    </div>
  );
}
