import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import { findDescription } from "@/features/tickets/description-find";
import { formatCount } from "@/lib/format";
import { matchesShortcut } from "@/lib/shortcuts";

type Matches = ReturnType<typeof findDescription>;
const NONE = { query: "", matches: [] as Matches, index: 0 };

/** Find in the open Document: ⌘F opens a strip under the bar. */
function DocumentFind({
  scroller,
  onUnfold,
}: {
  scroller: HTMLElement | null;
  /** Opens every folded section, so no match is out of sight. */
  onUnfold: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState(NONE);
  const input = useRef<HTMLInputElement>(null);
  const priorFocus = useRef<Element | null>(null);

  useEffect(() => {
    if (!scroller) return;
    const onKey = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        !matchesShortcut(event, "documents-find") ||
        scroller.closest("[hidden], [inert]")
      )
        return;
      // In a Tabs panel, a key from somewhere else in the window is not for this Document.
      const panel = scroller.closest("[data-tabs-panel]");
      if (
        panel &&
        event.target instanceof Node &&
        event.target !== document.body &&
        event.target !== document.documentElement &&
        event.target !== document &&
        !panel.contains(event.target)
      )
        return;
      event.preventDefault();
      priorFocus.current = document.activeElement;
      flushSync(() => setOpen(true));
      input.current?.select();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [scroller]);

  function find(query: string) {
    if (!scroller) return;
    let matches = findDescription(scroller, query);
    if (matches.some(({ block }) => block.closest("[data-folded]"))) {
      flushSync(onUnfold);
      matches = findDescription(scroller, query);
    }
    // Start with the first match at or below the top of what is in view.
    const top = scroller.getBoundingClientRect().top;
    const next = matches.findIndex(
      ({ block }) => block.getBoundingClientRect().bottom > top,
    );
    setSearch({ query, matches, index: Math.max(next, 0) });
  }

  // The ranges point into the text they were found in: find again when it changes.
  useEffect(() => {
    if (!open || !scroller || !search.query) return;
    const observer = new MutationObserver(() =>
      setSearch((value) => {
        const matches = findDescription(scroller, value.query);
        // The reader changed (a preview loaded): stay on the match the person is at.
        const index = Math.max(0, Math.min(value.index, matches.length - 1));
        return { ...value, matches, index };
      }),
    );
    observer.observe(scroller, {
      characterData: true,
      childList: true,
      subtree: true,
    });
    return () => observer.disconnect();
  }, [open, scroller, search.query]);

  const current = open ? search.matches[search.index] : undefined;
  useLayoutEffect(() => {
    const highlights = globalThis.CSS?.highlights;
    if (!open || typeof Highlight === "undefined" || !highlights) return;
    highlights.set(
      "document-find",
      new Highlight(
        ...search.matches
          .filter((match) => match !== current)
          .map((match) => match.range),
      ),
    );
    if (current)
      highlights.set("document-find-current", new Highlight(current.range));
    return () => {
      highlights.delete("document-find");
      highlights.delete("document-find-current");
    };
  }, [open, search, current]);

  /** The match last scrolled to: finding it again must not move the reader. */
  const shown = useRef("");
  useLayoutEffect(() => {
    if (!scroller || !current) {
      shown.current = "";
      return;
    }
    const key = `${search.index} ${search.query}`;
    if (shown.current === key) return;
    shown.current = key;
    const at = current.range.getBoundingClientRect?.();
    if (!at) return;
    const view = scroller.getBoundingClientRect();
    if (at.top < view.top || at.bottom > view.bottom)
      scroller.scrollBy?.({ top: at.top - view.top - view.height * 0.4 });
    // A wide table or code block scrolls sideways on its own.
    for (
      let box = current.range.startContainer.parentElement;
      box && box !== scroller;
      box = box.parentElement
    ) {
      if (box.scrollWidth <= box.clientWidth) continue;
      const frame = box.getBoundingClientRect();
      if (at.left < frame.left || at.right > frame.right)
        box.scrollBy?.({ left: at.left - frame.left - frame.width * 0.4 });
    }
  }, [scroller, current, search.index, search.query]);

  function step(direction: 1 | -1) {
    setSearch((value) => {
      const count = value.matches.length;
      return count
        ? { ...value, index: (value.index + direction + count) % count }
        : value;
    });
  }

  function close() {
    setOpen(false);
    setSearch(NONE);
    if (priorFocus.current instanceof HTMLElement)
      priorFocus.current.focus({ preventScroll: true });
  }

  if (!open) return null;
  return (
    <div
      role="search"
      aria-label="Find in Document"
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        close();
      }}
    >
      <DesktopIcon name="Search" size={14} />
      <Input
        ref={input}
        type="search"
        aria-label="Find in Document"
        placeholder="Find in Document"
        autoComplete="off"
        spellCheck={false}
        value={search.query}
        onChange={(event) => find(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
          event.preventDefault();
          step(event.shiftKey ? -1 : 1);
        }}
      />
      <span role="status">
        {!search.query.trim()
          ? ""
          : search.matches.length
            ? `${formatCount(search.index + 1)} of ${formatCount(search.matches.length)}`
            : "No matches"}
      </span>
      <IconButton
        label="Previous match"
        disabled={!search.matches.length}
        onClick={() => step(-1)}
      >
        <DesktopIcon name="ChevronUp" />
      </IconButton>
      <IconButton
        label="Next match"
        disabled={!search.matches.length}
        onClick={() => step(1)}
      >
        <DesktopIcon name="ChevronDown" />
      </IconButton>
      <IconButton label="Close find" onClick={close}>
        <DesktopIcon name="X" />
      </IconButton>
    </div>
  );
}

export { DocumentFind };
