import { useEffect, useEffectEvent, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { TagDot } from "./TagDot";
import {
  cutHash,
  hashAt,
  hashOptions,
  type HashOption,
  type NoteTagChoice,
} from "./note-tags";
import "./note-tags.css";

type Open = {
  query: string;
  index: number;
  /** Escape keeps what is typed until the word is left. */
  off: boolean;
  style: React.CSSProperties;
};

/**
 * The list under a `#` that is being typed, and its keys. `tags` come from the
 * caller: Quick Capture's window reads them its own way.
 */
export function useHashTags(
  tags: readonly NoteTagChoice[] | undefined,
  have: readonly string[],
  onPick: (tag: string, query: string) => void,
  /** The text before the caret now. */
  before: () => string | null,
) {
  const [open, setOpen] = useState<Open | null>(null);
  const id = useId();
  const options =
    open && !open.off && tags ? hashOptions(open.query, tags, have) : [];
  const index = Math.min(open?.index ?? 0, Math.max(0, options.length - 1));
  const pick = (option: HashOption) => {
    if (!open) return;
    setOpen(null);
    if (hashAt(before() ?? "") === open.query) onPick(option.name, open.query);
  };
  const moved = useEffectEvent(() => {
    const query = hashAt(before() ?? "");
    setOpen((now) => (now && query !== now.query ? null : now));
  });
  // Arrows, Home, End and clicks move the caret without typing.
  const listening = Boolean(open);
  useEffect(() => {
    if (!listening) return;
    const check = () => moved();
    document.addEventListener("keyup", check);
    document.addEventListener("pointerup", check);
    return () => {
      document.removeEventListener("keyup", check);
      document.removeEventListener("pointerup", check);
    };
  }, [listening]);
  return {
    open: options.length > 0,
    /** After typing: the text before the caret, and where the list goes. */
    typed(before: string | null, place: () => React.CSSProperties) {
      const query = before === null ? null : hashAt(before);
      if (query === null) return setOpen(null);
      setOpen((now) => ({
        query,
        index: 0,
        off: Boolean(now?.off && query),
        style: place(),
      }));
    },
    close: () => setOpen(null),
    /** True when the key was the list's. */
    keyDown(event: React.KeyboardEvent) {
      if (!open || !options.length) return false;
      const { key } = event;
      if (key === "ArrowDown" || key === "ArrowUp") {
        const by = key === "ArrowDown" ? 1 : options.length - 1;
        setOpen({ ...open, index: (index + by) % options.length });
      } else if (
        key === "Tab" ||
        (key === "Enter" && !event.metaKey && !event.ctrlKey)
      )
        pick(options[index]!);
      else if (key === "Escape") setOpen({ ...open, off: true });
      else return false;
      event.preventDefault();
      event.stopPropagation();
      return true;
    },
    list:
      open && options.length > 0
        ? createPortal(
            <div
              className="wb-tags-list"
              role="listbox"
              aria-label="Tags"
              id={id}
              style={open.style}
            >
              {options.map((option, at) => (
                <button
                  type="button"
                  role="option"
                  key={option.name}
                  aria-selected={at === index}
                  tabIndex={-1}
                  onPointerDown={(event) => {
                    event.preventDefault();
                    pick(option);
                  }}
                >
                  <TagDot option={option} />
                  <span>
                    {option.create ? `Create “${option.name}”` : option.name}
                  </span>
                </button>
              ))}
            </div>,
            document.body,
          )
        : null,
  };
}

/* Where the list goes: under the line with the `#`, or above `box` when the
 * window has no room below. */
function place(
  left: number,
  bottom: number,
  box: DOMRect,
): React.CSSProperties {
  const x = Math.max(8, Math.min(left, window.innerWidth - 258));
  // Five rows of 28px inside 4px of padding.
  return bottom + 6 + 148 > window.innerHeight
    ? { left: x, bottom: window.innerHeight - box.top + 6 }
    : { left: x, top: bottom + 6 };
}

/** The window position of the `#` that starts the word before the caret. */
function hashPosition(textarea: HTMLTextAreaElement) {
  const caret = textarea.selectionStart;
  const before = textarea.value.slice(0, caret);
  const hash = before.lastIndexOf("#");
  const style = getComputedStyle(textarea);
  const mirror = document.createElement("div");
  for (const name of [
    "boxSizing",
    "width",
    "padding",
    "borderWidth",
    "fontFamily",
    "fontSize",
    "fontWeight",
    "fontStyle",
    "fontVariationSettings",
    "fontFeatureSettings",
    "lineHeight",
    "textIndent",
    "letterSpacing",
    "textTransform",
    "wordBreak",
    "overflowWrap",
  ] as const)
    mirror.style[name] = style[name];
  mirror.style.whiteSpace = "pre-wrap";
  mirror.style.position = "absolute";
  mirror.style.visibility = "hidden";
  mirror.textContent = before.slice(0, hash);
  const word = document.createElement("span");
  word.textContent = before.slice(hash);
  mirror.append(word);
  document.body.append(mirror);
  const rect = textarea.getBoundingClientRect();
  // The line box, not the letters: the list hangs 6px under the line.
  const line = parseFloat(style.lineHeight) || word.offsetHeight;
  const top = parseFloat(style.paddingTop) || 0;
  const lines = Math.floor((word.offsetTop - top + line / 2) / line) + 1;
  const position = {
    left: rect.left + word.offsetLeft,
    bottom: rect.top + top + lines * line - textarea.scrollTop,
  };
  mirror.remove();
  return position;
}

/**
 * `#` in a textarea. Choosing a tag takes the typed word out of `value`; what
 * was pasted or dropped never opens the list.
 */
export function useTextareaHash(
  input: React.RefObject<HTMLTextAreaElement | null>,
  {
    known,
    value,
    tags,
    change,
  }: {
    known: readonly NoteTagChoice[] | undefined;
    value: string;
    tags: readonly string[];
    change: (patch: { text?: string; tags?: string[] }) => void;
  },
) {
  const pasted = useRef(false);
  const before = () =>
    input.current?.value.slice(0, input.current.selectionStart) ?? null;
  const hash = useHashTags(
    known,
    tags,
    (tag, query) => {
      const cut = cutHash(value, before()!.length, query);
      change({ text: cut.text, tags: [...tags, tag] });
      requestAnimationFrame(() =>
        input.current?.setSelectionRange(cut.caret, cut.caret),
      );
    },
    before,
  );
  return {
    ...hash,
    onPaste: () => {
      pasted.current = true;
    },
    onChange(event: React.ChangeEvent<HTMLTextAreaElement>) {
      const target = event.target;
      const type = (event.nativeEvent as InputEvent).inputType ?? "";
      const quiet = pasted.current || type.startsWith("insertFrom");
      pasted.current = false;
      change({ text: target.value });
      hash.typed(
        quiet ? null : target.value.slice(0, target.selectionStart),
        () => {
          const at = hashPosition(target);
          const box =
            target.closest(".wb-sheet, .wb-field")?.getBoundingClientRect() ??
            target.getBoundingClientRect();
          return place(at.left - 6, at.bottom, box);
        },
      );
    },
  };
}

/**
 * `#` in the note editor, which hands over the text before its caret and takes
 * typed characters back itself.
 */
export function useEditorHash(
  known: readonly NoteTagChoice[] | undefined,
  tags: readonly string[],
  editor: React.RefObject<{
    before: () => string | null;
    remove: (count: number) => void;
  } | null>,
  onPick: (tag: string) => void,
) {
  const before = () => editor.current?.before() ?? null;
  const hash = useHashTags(
    known,
    tags,
    (tag, query) => {
      // The word and the space before it.
      const spaced = /[ \t]#[^#]*$/.test(before() ?? "") ? 1 : 0;
      editor.current?.remove(query.length + 1 + spaced);
      onPick(tag);
    },
    before,
  );
  // A shortcut's letter types nothing, even when it is let go after ⌘ or Ctrl.
  const chord = useRef(false);
  return {
    ...hash,
    keyDown(event: React.KeyboardEvent) {
      // AltGr reads as Ctrl+Alt, and does type.
      chord.current = (event.ctrlKey || event.metaKey) && !event.altKey;
      return hash.keyDown(event);
    },
    keyUp(event: React.KeyboardEvent) {
      if (chord.current || event.ctrlKey || event.metaKey) return;
      if (event.key.length !== 1 && event.key !== "Backspace") return;
      const note = event.currentTarget.closest<HTMLElement>(".wb-note");
      if (note) this.typedIn(note);
    },
    /** After a key that types or deletes. */
    typedIn(note: HTMLElement) {
      hash.typed(editor.current?.before() ?? null, () => {
        const selection = window.getSelection();
        const range = selection?.rangeCount ? selection.getRangeAt(0) : null;
        const card = note.getBoundingClientRect();
        const caret = range?.getBoundingClientRect?.() ?? card;
        const query = hashAt(editor.current?.before() ?? "") ?? "";
        const text = range?.startContainer;
        let left = caret.left;
        if (text && text.nodeType === Node.TEXT_NODE) {
          const word = document.createRange();
          word.setStart(
            text,
            Math.max(0, range!.startOffset - query.length - 1),
          );
          left = word.getBoundingClientRect?.().left ?? left;
        }
        // Near the note's foot the list goes under the whole note.
        const low = caret.bottom > card.bottom - 30;
        return place(left - 6, low ? card.bottom : caret.bottom, card);
      });
    },
  };
}
