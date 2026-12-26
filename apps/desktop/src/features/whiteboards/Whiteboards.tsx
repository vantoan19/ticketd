import { useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import { overlays, typing } from "@/app/use-command-keys";
import { Button } from "@/components/ui/button";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  useStatusLine,
  useStatusLineInset,
} from "@/components/ui/use-status-line";
import { MainObjectHeaderControls } from "@/features/tabs/MainObjectWorkspace";
import {
  defaultQuickCaptureClient,
  shortcutTokens,
} from "@/features/quick-capture/client";
import { writeClipboard } from "@/lib/clipboard";
import { exitDuration } from "@/lib/motion-tokens";
import { modifierKeyLabel } from "@/lib/platform";
import { useRead, useWrote } from "@/lib/workspace-reads";
import {
  boardNotesRead,
  boardsRead,
  SCRATCHPAD_BOARD_ID,
  whiteboardApi,
  type Note,
} from "./api";
import { BoardField, Sheet, type Writing } from "./NoteEditors";
import { BoardChrome } from "./BoardChrome";
import { useBoardTabs } from "./BoardTabs";
import {
  estimatedHeight,
  fitView,
  readingOrder,
  revealView,
  ZOOM,
  zoomView,
  type Box,
  type View,
} from "./board-view";
import { boardLink } from "./links";
import { NoteCanvas, type Fresh } from "./NoteCanvas";
import { PadMenuRows } from "./PadMenu";
import { padOpenSeat, padSeat, padSize } from "./pad-seat";
import { useElementSize } from "./use-element-size";
import { draftBody, useNoteDraft } from "./use-note-draft";
import { useUndo } from "./use-undo";
import "./whiteboards.css";

/** A note to bring into view; the key changes each time it is asked for. */
export type NoteTarget = { noteId: string; key: number; error?: string };

type Props = {
  /** The open board, or the gallery. */
  board: string | null;
  onBoard: (board: string | null) => void;
  /** Whether the page is on screen: its keys work only then. */
  active: boolean;
  target?: NoteTarget | undefined;
};

/** The design's open and close, and the way there from each other. */
const LIFT_MS = 240;
const GLIDE_MS = 260;
const NONE: ReadonlySet<string> = new Set();

/** The gallery with Scratchpad's sheet, and a board opened from it. */
export function Whiteboards(props: Props) {
  return (
    <section
      className="wb-pane"
      aria-label="Whiteboards"
      data-view={props.board ? "board" : "gallery"}
    >
      <StatusLineRegion>
        <Page {...props} />
      </StatusLineRegion>
    </section>
  );
}

function Page({ board, onBoard, active, target }: Props) {
  const open = board !== null;
  const boardId = board ?? SCRATCHPAD_BOARD_ID;
  const scratchpad = boardId === SCRATCHPAD_BOARD_ID;
  const boards = useRead(boardsRead, null);
  const notes = useRead(boardNotesRead, boardId);
  const list = useMemo(() => notes.value ?? [], [notes.value]);
  const name = boards.value?.find((item) => item.id === boardId)?.name;
  const wrote = useWrote();
  const statusLine = useStatusLine();
  const fail = (message: string) => statusLine.show({ message, tone: "error" });

  const [bodyRef, body] = useElementSize<HTMLDivElement>();
  // The pane with its Tabs: how narrow the window is, whatever they take.
  const [frameRef, frame] = useElementSize<HTMLDivElement>();
  const main = useRef<HTMLDivElement>(null);
  const tabs = useBoardTabs({
    boardId,
    name,
    active: active && open,
    width: frame.w,
    mainRef: main,
  });
  const size = padSize(frame.w || body.w);
  const slim = size === "slim";
  const seat = useMemo(() => padSeat(list, size), [list, size]);

  const [view, setView] = useState<View | null>(null);
  const shown = (open && view) || seat;
  const [tool, setTool] = useState<"select" | "hand">("select");
  const [selection, setSelection] = useState(NONE);
  const [focused, setFocused] = useState<string | null>(null);
  const [fresh, setFresh] = useState<Fresh | null>(null);
  const [glide, setGlide] = useState(false);
  const [lift, setLift] = useState<"on" | "done" | "back" | "back-far" | null>(
    null,
  );
  const [from, setFrom] = useState<string>();
  const [heights, setHeights] = useState<ReadonlyMap<string, number>>(
    () => new Map(),
  );
  const gallery = useRef<HTMLDivElement>(null);
  const sheet = useRef<HTMLTextAreaElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const pane = useRef<HTMLDivElement>(null);
  // The motion's marks leave once it has played.
  useEffect(() => {
    if (!glide) return;
    const timer = setTimeout(() => setGlide(false), GLIDE_MS);
    return () => clearTimeout(timer);
  }, [glide, view]);
  useEffect(() => {
    if (!fresh) return;
    const timer = setTimeout(() => setFresh(null), GLIDE_MS);
    return () => clearTimeout(timer);
  }, [fresh]);
  useEffect(() => {
    if (!lift || lift === "on") return;
    const timer = setTimeout(() => setLift(null), GLIDE_MS);
    return () => clearTimeout(timer);
  }, [lift]);
  const opening = useRef<number>(undefined);
  useEffect(() => () => clearTimeout(opening.current), []);

  const boxes = (items: readonly Note[]): Box[] =>
    items.map((note) => ({
      x: note.x,
      y: note.y,
      w: note.width,
      h: heights.get(note.id) ?? estimatedHeight(note),
    }));
  const glideTo = (next: View) => {
    setGlide(true);
    setView(next);
  };
  const reveal = (items: readonly Note[], near = false) => {
    // Not laid out yet: there is nothing to bring anything into.
    if (!body.w) return;
    const next = revealView(boxes(items), shown, body, near);
    if (next !== shown) glideTo(next);
  };

  // The board keeps the place it had on the card until the person moves it.
  if (open && !view && notes.value && body.w) setView(seat);

  /* A note asked for, by the card, Quick Capture or a link. */
  const [pending, setPending] = useState<string | null>(null);
  const [asked, setAsked] = useState<number>();
  if (target && asked !== target.key) {
    setAsked(target.key);
    if (!target.error) setPending(target.noteId);
  }

  /* Opening and closing. */
  const openBoard = (noteId?: string) => {
    if (open || lift === "on") return;
    setPending(noteId ?? null);
    const arrive = () => {
      onBoard(SCRATCHPAD_BOARD_ID);
      setView(seat);
      // A narrow pane has no room beside the card: the notes go full size.
      if (slim) glideTo(padOpenSeat(list));
    };
    if (!exitDuration()) return arrive();
    setLift("on");
    opening.current = window.setTimeout(() => {
      arrive();
      setLift("done");
    }, LIFT_MS);
  };
  // However it was left (its crumb, the sidebar, Back), closing plays the same.
  const [wasOpen, setWasOpen] = useState(open);
  if (wasOpen !== open) {
    setWasOpen(open);
    setSelection(NONE);
    setFocused(null);
    if (!open) {
      const left = view ?? seat;
      setView(null);
      setTool("select");
      setPending(null);
      if (exitDuration()) {
        setFrom(`translate(${left.x}px, ${left.y}px) scale(${left.z})`);
        setLift(
          Math.hypot(left.x - seat.x, left.y - seat.y) > 700
            ? "back-far"
            : "back",
        );
      }
    }
  }

  const wanted = list.find((item) => item.id === pending);
  if (wanted && !open) {
    if (selection.size !== 1 || !selection.has(wanted.id))
      setSelection(new Set([wanted.id]));
  } else if (wanted && view && body.w && lift !== "on") {
    setPending(null);
    setSelection(new Set([wanted.id]));
    setFocused(wanted.id);
    reveal([wanted]);
  }

  const showError = useEffectEvent(() => {
    if (target?.error) fail(`Could not open the note: ${target.error}`);
    else if (!open) gallery.current?.scrollTo?.({ top: 0 });
  });
  useEffect(() => {
    if (target) showError();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once per asking
  }, [target?.key]);

  /* What was being written goes on in the field. */
  const writing = useNoteDraft();
  const resume = useEffectEvent(() => {
    if (!pending && writing.draft.text)
      field.current?.focus({ preventScroll: true });
  });
  useEffect(() => {
    if (open) resume();
  }, [open]);

  /* Notes that arrive on the open board, from here or elsewhere, come into view. */
  const [known, setKnown] = useState<{ board: string; notes: Note[] }>();
  if (notes.value && known?.notes !== notes.value) {
    setKnown({ board: boardId, notes: notes.value });
    if (open && view && known?.board === boardId) {
      const before = new Set(known.notes.map((note) => note.id));
      const added = notes.value.filter((note) => !before.has(note.id));
      if (added.length) reveal(added, true);
    }
  }

  const undo = useUndo(
    () => void wrote(),
    (error) => fail(String(error)),
  );
  const adding = useRef(false);
  const request = useRef<{ body: string; id: string }>(undefined);
  const add = async () => {
    const text = draftBody(writing.draft);
    if (!text || adding.current) return;
    adding.current = true;
    // A retry of the same note is the same request.
    if (request.current?.body !== text)
      request.current = { body: text, id: crypto.randomUUID() };
    try {
      const note = await whiteboardApi.create(text, request.current.id);
      request.current = undefined;
      // Anything typed since then is the next note.
      if (draftBody(writing.current()) === text)
        writing.change({ text: "", picture: null });
      undo.did({ kind: "add-note", noteId: note.id });
      arrive(note);
      await wrote();
    } catch (error) {
      fail(`Could not add the note: ${String(error)}`);
    } finally {
      adding.current = false;
    }
  };
  const arrive = (note: Note) => {
    const next = padSeat([...list, note], size);
    const down = next.y - seat.y;
    // The first column's new note comes out from behind the sheet.
    const behind = !open && !slim && note.x === 84;
    setFresh({
      id: note.id,
      fx: behind ? Math.round((22 - next.x) / next.z - note.x) : 0,
      fy: open ? 8 : behind ? down : down + 8,
      soft: !behind,
    });
    if (!open) setGlide(true);
  };

  const copyLink = () =>
    void writeClipboard(boardLink(boardId, name ?? "Scratchpad")).then(
      (failure) =>
        statusLine.show(
          failure
            ? { message: `Could not copy the link: ${failure}`, tone: "error" }
            : { message: "Copied the link" },
        ),
    );
  const selectAll = () => setSelection(new Set(list.map((note) => note.id)));
  const fit = () => glideTo(fitView(boxes(list), body));
  const zoom = (z: number) => setView(zoomView(shown, z, body));

  /* Focus follows the keyboard to a note that may only now be drawn. */
  const wantFocus = useRef(false);
  useEffect(() => {
    if (!wantFocus.current || !focused) return;
    const node = pane.current?.querySelector<HTMLElement>(
      `[data-note="${focused}"]`,
    );
    if (!node) return;
    wantFocus.current = false;
    node.focus({ preventScroll: true });
  });

  const keys = (event: KeyboardEvent) => {
    const from = event.target as HTMLElement;
    // The Tabs keep their own keys.
    if (from.closest?.(`${overlays}, [data-tabs-panel]`)) return;
    if (event.defaultPrevented) return;
    const mod = event.metaKey || event.ctrlKey;
    const key = event.key.toLowerCase();
    const inField = Boolean(from.closest?.(typing));
    if (mod && key === "z" && !event.altKey) {
      // An empty sheet or field has no typing of its own to take back.
      if (inField && !(from.matches("[data-note-writer]") && writing.empty))
        return;
      event.preventDefault();
      void (event.shiftKey ? undo.redo() : undo.undo());
      return;
    }
    if (inField) return;
    const done = () => event.preventDefault();
    if (key === "a" && !mod && !event.altKey) {
      done();
      (open ? field : sheet).current?.focus({ preventScroll: true });
      return;
    }
    if (!open) return;
    // Buttons, menus and the sidebar keep their own keys.
    const onCanvas =
      from === document.body || Boolean(from.closest?.(".wb-canvas"));
    if (mod) {
      if (key === "a" && onCanvas) {
        done();
        selectAll();
      }
      return;
    }
    if (event.key === "Tab" && onCanvas && list.length) {
      const order = readingOrder(list);
      const at = order.findIndex((note) => note.id === focused);
      const next =
        at < 0
          ? order[event.shiftKey ? order.length - 1 : 0]
          : order[at + (event.shiftKey ? -1 : 1)];
      if (!next) return;
      done();
      wantFocus.current = true;
      setFocused(next.id);
      reveal([next]);
    } else if (event.key === " " && onCanvas && focused) {
      done();
      const next = new Set(selection);
      if (!next.delete(focused)) next.add(focused);
      setSelection(next);
    } else if (event.key.startsWith("Arrow") && onCanvas && !selection.size) {
      // Arrows move selected notes once a board can move them.
      done();
      const by = event.shiftKey ? 192 : 48;
      const x = { ArrowLeft: -by, ArrowRight: by }[event.key] ?? 0;
      const y = { ArrowUp: -by, ArrowDown: by }[event.key] ?? 0;
      setView({ x: shown.x - x, y: shown.y - y, z: shown.z });
    } else if (key === "v" || key === "h") {
      done();
      setTool(key === "v" ? "select" : "hand");
    } else if (key === "+" || key === "=") {
      done();
      zoom(shown.z * ZOOM.step);
    } else if (key === "-") {
      done();
      zoom(shown.z / ZOOM.step);
    } else if (key === "0") {
      done();
      fit();
    } else if (event.key === "Escape") {
      if (tool !== "select") setTool("select");
      else if (selection.size) setSelection(NONE);
      else return;
      done();
    }
  };
  const onKey = useEffectEvent(keys);
  useEffect(() => {
    // Tabs that cover the board take its keys with them.
    if (!active || tabs.expanded) return;
    const listen = (event: KeyboardEvent) => onKey(event);
    window.addEventListener("keydown", listen);
    return () => window.removeEventListener("keydown", listen);
  }, [active, tabs.expanded]);

  const written: Writing = {
    draft: writing.draft,
    change: writing.change,
    empty: writing.empty,
    onAdd: () => void add(),
    onError: fail,
  };
  const failed = [boards, notes].find(
    (state) => state.value === undefined && state.failure,
  );
  const dots = {
    "--wb-x": `${shown.x}px`,
    "--wb-y": `${shown.y}px`,
    "--wb-z": shown.z,
    ...(from && { "--wb-from": from }),
  } as React.CSSProperties;
  return (
    <div
      ref={frameRef}
      className="main-object-workspace"
      data-tabs-expanded={tabs.expanded ? "" : undefined}
      onFocus={tabs.rememberFocus}
    >
      <div ref={main} className="main-object-main" inert={tabs.expanded}>
        {open ? (
          <PaneHeader
            title={name ?? ""}
            count={notes.value && <Count>{list.length}</Count>}
            leading={
              <ReturnCrumb
                origin="Whiteboards"
                iconOnly={slim}
                onReturn={() => onBoard(null)}
              />
            }
            actions={
              <BoardActions
                compact={body.w < 620}
                onSelectAll={selectAll}
                onCopyLink={copyLink}
                onStartChat={tabs.startChat}
                controls={tabs.controls}
              />
            }
          />
        ) : (
          <PaneHeader
            title="Whiteboards"
            count={boards.value && <Count>{boards.value.length}</Count>}
            actions={
              <>
                {/* Search, filters, the menu and new boards arrive with their tickets. */}
                <IconButton label="Search whiteboards">
                  <DesktopIcon name="Search" />
                </IconButton>
                <IconButton label="Filter notes">
                  <DesktopIcon name="ListFilter" />
                </IconButton>
                <IconButton label="More">
                  <DesktopIcon name="MoreHorizontal" />
                </IconButton>
                <span className="wb-new">
                  <Button variant="default" size="sm">
                    <DesktopIcon name="Plus" size="inherit" />
                    <span>New board</span>
                  </Button>
                </span>
              </>
            }
          />
        )}
        <div
          className="wb-body"
          ref={(node) => {
            bodyRef.current = node;
            pane.current = node;
          }}
          data-size={size}
          data-lift={lift ?? undefined}
          data-glide={glide || undefined}
          onFocus={(event) => {
            const note = (event.target as HTMLElement).dataset.note;
            if (note) setFocused(note);
          }}
        >
          <div className="wb-gallery" ref={gallery}>
            {failed?.failure ? (
              <FailureState
                failure={failed.failure}
                onRetry={() => void failed.retry()}
              />
            ) : (
              <>
                <section
                  className="wb-pad"
                  aria-label={open ? `${name} notes` : "Scratchpad"}
                >
                  <ContextMenuTarget
                    label="Scratchpad actions"
                    ring="card"
                    disabled={open}
                    menu={() => (
                      <PadMenuRows
                        onOpen={() => openBoard()}
                        onCopy={copyLink}
                      />
                    )}
                  >
                    <div className="wb-desk" style={dots}>
                      <NoteCanvas
                        notes={list}
                        view={shown}
                        onView={setView}
                        mode={open ? tool : "card"}
                        selection={selection}
                        onSelection={setSelection}
                        focused={focused}
                        fresh={fresh}
                        heights={heights}
                        onHeights={(measured) =>
                          setHeights((now) => new Map([...now, ...measured]))
                        }
                        onOpen={(noteId) => openBoard(noteId ?? undefined)}
                      />
                    </div>
                  </ContextMenuTarget>
                  {!open && (
                    <>
                      <div className="wb-label">
                        <h2>Scratchpad</h2>
                        {list.length > 0 && <Count>{list.length}</Count>}
                        <span className="wb-fill" />
                        <DropdownMenu>
                          <span className="wb-pad-more">
                            <DropdownMenuTrigger asChild>
                              <IconButton
                                label="Scratchpad actions"
                                size="icon-compact"
                              >
                                <DesktopIcon name="MoreHorizontal" />
                              </IconButton>
                            </DropdownMenuTrigger>
                          </span>
                          <DropdownMenuContent align="end" className="w-64">
                            <PadMenuRows
                              onOpen={() => openBoard()}
                              onCopy={copyLink}
                            />
                          </DropdownMenuContent>
                        </DropdownMenu>
                        <IconButton
                          label="Open Scratchpad"
                          tooltipLabel="Open"
                          size="icon-compact"
                          onClick={() => openBoard()}
                        >
                          <DesktopIcon name="Maximize2" />
                        </IconButton>
                      </div>
                      <Sheet input={sheet} {...written} />
                      {notes.value?.length === 0 && <CaptureHint />}
                    </>
                  )}
                </section>
                {!open && (
                  <div className="wb-over">
                    {boards.value?.length === 1 && (
                      <div className="wb-none">
                        <EmptyState
                          icon={<DesktopIcon name="Whiteboard" size={20} />}
                          title="Give an idea its own board"
                          description="Group notes, connect them and think them through in Chat."
                        />
                      </div>
                    )}
                  </div>
                )}
              </>
            )}
          </div>
          {open && !failed && (
            <BoardChrome
              tool={tool}
              onTool={setTool}
              undo={undo}
              zoom={shown.z}
              slim={slim}
              onZoom={zoom}
              onFit={fit}
              empty={notes.value?.length === 0}
              selected={list.filter((note) => selection.has(note.id))}
              boxes={boxes}
              view={shown}
              size={body}
              field={
                scratchpad ? <BoardField input={field} {...written} /> : null
              }
            />
          )}
        </div>
      </div>
      {tabs.panel}
    </div>
  );
}

function CaptureHint() {
  const [shortcut, setShortcut] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    void defaultQuickCaptureClient
      .settings()
      .then((prefs) => live && setShortcut(prefs.shortcut))
      // No shortcut to name: no hint.
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);
  if (!shortcut) return null;
  const mac = modifierKeyLabel() === "⌘";
  return (
    <p className="wb-hint">
      Press <kbd>{shortcutTokens(shortcut, mac).join(mac ? "" : "+")}</kbd> in
      any app to put a thought here.
    </p>
  );
}

function BoardActions({
  compact,
  onSelectAll,
  onCopyLink,
  onStartChat,
  controls,
}: {
  compact: boolean;
  onSelectAll: () => void;
  onCopyLink: () => void;
  onStartChat: () => void;
  controls: React.ComponentProps<typeof MainObjectHeaderControls>;
}) {
  useStatusLineInset(60);
  return (
    <>
      {/* Find and filters arrive with their tickets. */}
      {compact ? (
        <IconButton
          label="Start chat with this board"
          tooltipLabel="Start chat"
          onClick={onStartChat}
        >
          <DesktopIcon name="MessageCircle" />
        </IconButton>
      ) : (
        <span className="wb-start-chat">
          <Button variant="outline" size="compact" onClick={onStartChat}>
            <DesktopIcon name="MessageCircle" size={14} />
            Start chat
          </Button>
        </span>
      )}
      <IconButton label="Find on this board" shortcut={["Mod", "F"]}>
        <DesktopIcon name="Search" />
      </IconButton>
      <IconButton label="Filter by tag">
        <DesktopIcon name="ListFilter" />
      </IconButton>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <IconButton label="Board actions" tooltipLabel="More">
            <DesktopIcon name="MoreHorizontal" />
          </IconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-64">
          <DropdownMenuItem onSelect={onSelectAll}>
            <DesktopIcon name="SquareMousePointer" size={14} />
            Select all
            <DropdownMenuShortcut>⌘A</DropdownMenuShortcut>
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={onCopyLink}>
            <DesktopIcon name="Link2" size={14} />
            Copy link
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <MainObjectHeaderControls {...controls} />
    </>
  );
}
