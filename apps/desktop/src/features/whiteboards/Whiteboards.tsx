import { failureText } from "@/lib/api/describe-failure";
import {
  useCallback,
  useEffect,
  useEffectEvent,
  useMemo,
  useRef,
  useState,
} from "react";
import { overlays, typing } from "@/app/use-command-keys";
import { Button } from "@/components/ui/button";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { useNativeFileDrop } from "@/features/attachments/use-native-file-drop";
import { attachments, type CaptureSource } from "@/lib/api/attachments";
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
import { skip, useRead, useWrote } from "@/lib/workspace-reads";
import { BoardCards } from "./BoardCards";
import {
  BoardMenuRows,
  CanvasMenuRows,
  CardMenuRows,
  NoteMenuRows,
} from "./BoardMenus";
import {
  boardNotesRead,
  boardPreviewsRead,
  boardsRead,
  NOTE_CAPTURED,
  SCRATCHPAD_BOARD_ID,
  TRASH,
  whiteboardApi,
  type MoveTarget,
  type Note,
  type NoteChange,
  type Place,
} from "./api";
import { BoardField, Sheet, type Writing } from "./NoteEditors";
import { BoardChrome, type Tool } from "./BoardChrome";
import { useBoardTabs } from "./BoardTabs";
import {
  RESTORED_NOTES,
  SHOW_NOTE,
  type RestoredNotes,
} from "@/features/chats/board-chat";
import { useLinkedWork } from "./use-linked-work";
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
import { boardLink, noteLink } from "./links";
import { chordKeys } from "./chord";
import { NoteCanvas, type Fresh } from "./NoteCanvas";
import { padOpenSeat, padSeat, padSize } from "./pad-seat";
import { useElementSize } from "./use-element-size";
import { draftBody, useNoteDraft } from "./use-note-draft";
import { useBoardNotes } from "./use-board-notes";
import { useArrangement } from "./use-arrangement";
import { wells, wholeGroup } from "./arrange";
import { UNSAVED, useNoteEdit } from "./use-note-edit";
import type { Step } from "./use-undo";
import {
  FindOnBoard,
  MoveList,
  SearchField,
  SearchResults,
  type MoveAnchor,
} from "./Find";
import { NoteTagPicker } from "./NoteTags";
import { TagFilterButton, TagFilterLine, TaggedRows } from "./TagFilter";
import { leftOut } from "./note-tags";
import { GalleryMore } from "./GalleryMore";
import { WhiteboardRoutes, type PageProps } from "./WhiteboardRoutes";
import "./whiteboards.css";

/** A note to bring into view; the key changes each time it is asked for. */
export type NoteTarget = {
  noteId: string | string[];
  key: number;
  error?: string;
};

export type Props = {
  /** The open board, Trash, or the gallery. */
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
const ORIGIN: View = { x: 0, y: 0, z: 1 };
const PICTURE_FILE = /\.(png|jpe?g|gif|webp|avif|bmp|svg)$/i;
const fileName = (source: CaptureSource) =>
  typeof source === "string" ? source.split(/[\\/]/).at(-1)! : source.name;

/** The gallery with Scratchpad's sheet and the boards, and a board opened from it. */
export function Whiteboards(props: Props) {
  return (
    <section
      className="wb-pane"
      aria-label="Whiteboards"
      data-view={props.board ? "board" : "gallery"}
    >
      <StatusLineRegion>
        <WhiteboardRoutes {...props} page={Page} />
      </StatusLineRegion>
    </section>
  );
}

function Page({
  board,
  onBoard,
  active,
  target,
  undo,
  trash,
  kept,
  returned,
}: PageProps) {
  const open = board !== null;
  const boardId = board ?? SCRATCHPAD_BOARD_ID;
  const scratchpad = boardId === SCRATCHPAD_BOARD_ID;
  const boards = useRead(boardsRead, null);
  const previews = useRead(boardPreviewsRead, open ? skip : null);
  const notes = useRead(boardNotesRead, boardId);
  const saved = useMemo(() => notes.value ?? [], [notes.value]);
  const name = boards.value?.find((item) => item.id === boardId)?.name;
  const wrote = useWrote();
  const statusLine = useStatusLine();
  const fail = (message: string) => statusLine.show({ message, tone: "error" });
  const changes = useBoardNotes({ notes: saved, undo, wrote, fail });
  const edit = useNoteEdit(board, changes, notes.value);
  const list = changes.list;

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
  const work = useLinkedWork({
    boardId,
    boardName: name ?? "Scratchpad",
    open: tabs.openRecord,
    onMade: (noteId, recordId, id) =>
      undo.did({ kind: "link", noteId, recordId }, id),
  });
  const size = padSize(frame.w || body.w);
  const slim = size === "slim";
  const going = useMemo(() => new Set(tabs.going), [tabs.going]);
  const cardSeat = useMemo(() => padSeat(list, size), [list, size]);
  // A named board opens at its origin, or where it was restored; Scratchpad
  // where its card shows it.
  const seat = scratchpad ? cardSeat : (kept ?? ORIGIN);

  const [view, setView] = useState<View | null>(null);
  const shown = (open && view) || seat;
  const [tool, setTool] = useState<Tool>("select");
  const [selection, setSelected] = useState(NONE);
  const [coloring, setColoring] = useState(false);
  const setSelection = (next: ReadonlySet<string>) => {
    setSelected(next);
    setColoring(false);
  };
  const [aimed, setAimed] = useState<{
    ids: readonly string[];
    point: { x: number; y: number };
    client: { x: number; y: number };
  }>({ ids: [], point: { x: 0, y: 0 }, client: { x: 0, y: 0 } });
  // The gallery's search (null while off), kept for the way back from a result.
  const [search, setSearch] = useState<string | null>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const searchScroll = useRef(0);
  const [finding, setFinding] = useState<string | null>(null);
  // The words a search or Find led to, on one note.
  const [marked, setMarked] = useState<{
    board: string;
    id: string;
    words: string;
  } | null>(null);
  const [moving, setMoving] = useState<{
    ids: string[];
    anchor: MoveAnchor;
  } | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [picking, setPicking] = useState(false);
  // The gallery's filter is kept; a board's ends when it is left.
  const [galleryTags, setGalleryTags] = useState<string[]>([]);
  const [boardTags, setBoardTags] = useState<string[]>([]);
  const [renaming, setRenaming] = useState<{
    board: string;
    name: string;
  } | null>(null);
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

  const arrangement = useArrangement({
    boardId,
    changes,
    undo,
    wrote,
    fail,
    selection,
    tool,
    setTool,
  });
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
  /* Notes that go to the Chat come into view, once the Tabs have their room. */
  const [sharing, setSharing] = useState<readonly string[]>([]);
  const share = (ids: readonly string[]) => {
    tabs.share(ids);
    setSharing(ids);
  };
  const showShared = useEffectEvent(() => {
    reveal(
      list.filter((note) => sharing.includes(note.id)),
      true,
    );
    setSharing([]);
  });
  useEffect(() => {
    if (!sharing.length) return;
    const settled = setTimeout(() => showShared(), 100);
    return () => clearTimeout(settled);
  }, [sharing, body.w]);

  // The board keeps the place it had on the card until the person moves it.
  if (open && !view && notes.value && body.w) setView(seat);

  /* A note asked for, by the card, Quick Capture or a link. */
  const [pending, setPending] = useState<string | string[] | null>(null);
  const showNote = useEffectEvent((event: Event) => {
    const {
      boardId: of,
      noteId,
      kept,
    } = (
      event as CustomEvent<{
        boardId: string;
        noteId: string | string[];
        kept: Note | undefined;
      }>
    ).detail;
    if (of !== board) return;
    // "Save as note" in a Chat beside the board is the person's own step.
    if (kept) undo.did({ kind: "add", notes: [kept] });
    setPending(noteId);
  });
  // So is a Chat's Restore.
  const restored = useEffectEvent((event: Event) => {
    const {
      boardId: of,
      step,
      message,
    } = (event as CustomEvent<RestoredNotes>).detail;
    // Off screen, the Chat that asked says so itself.
    if (!active || of !== board) return;
    event.preventDefault();
    if (step) undo.did(step, of);
    statusLine.show({
      message,
      ...(step && {
        action: { label: "Undo", run: () => undo.takeBack(step, of) },
      }),
    });
  });
  /* The canvas goes after the person's own notes only: never an agent's, the
     command line's or one that synced in. */
  const [arriving, setArriving] = useState<readonly string[]>([]);
  const bring = (notes: readonly (string | Note)[]) =>
    setArriving((now) => [
      ...now,
      ...notes.map((note) => (typeof note === "string" ? note : note.id)),
    ]);
  const captured = useEffectEvent((event: Event) => {
    if (board === SCRATCHPAD_BOARD_ID)
      bring([(event as CustomEvent<string>).detail]);
  });
  useEffect(() => {
    window.addEventListener(SHOW_NOTE, showNote);
    window.addEventListener(RESTORED_NOTES, restored);
    window.addEventListener(NOTE_CAPTURED, captured);
    return () => {
      window.removeEventListener(NOTE_CAPTURED, captured);
      window.removeEventListener(SHOW_NOTE, showNote);
      window.removeEventListener(RESTORED_NOTES, restored);
    };
  }, []);
  const [had, setHad] = useState(returned);
  if (had !== returned) {
    setHad(returned);
    bring(returned ?? []);
  }
  const [asked, setAsked] = useState<number>();
  if (target && asked !== target.key) {
    setAsked(target.key);
    if (!target.error) setPending(target.noteId);
  }

  /* Opening and closing. */
  const openScratchpad = (noteId?: string) => {
    if (open || lift === "on") return;
    setPending(noteId ?? null);
    const arrive = () => {
      onBoard(SCRATCHPAD_BOARD_ID);
      setView(padSeat(list, size));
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
  // However it was left (its crumb, the sidebar, Back), closing Scratchpad
  // plays the same.
  const [was, setWas] = useState(board);
  if (was !== board) {
    setWas(board);
    setSelection(NONE);
    setFocused(null);
    setBoardTags([]);
    setPicking(false);
    setView(null);
    setTool("select");
    setFinding(null);
    setMoving(null);
    setArriving([]);
    if (!open) {
      setMarked(null);
      setPending(null);
      if (was === SCRATCHPAD_BOARD_ID && exitDuration()) {
        const left = view ?? seat;
        setFrom(`translate(${left.x}px, ${left.y}px) scale(${left.z})`);
        setLift(
          Math.hypot(left.x - cardSeat.x, left.y - cardSeat.y) > 700
            ? "back-far"
            : "back",
        );
      }
    }
  }

  const asking = [pending ?? []].flat();
  const wanted = list.filter((item) => asking.includes(item.id));
  if (wanted.length && !open) {
    if (
      selection.size !== wanted.length ||
      !wanted.every((note) => selection.has(note.id))
    )
      setSelection(new Set(wanted.map((note) => note.id)));
  } else if (wanted.length && view && body.w && lift !== "on") {
    setPending(null);
    setSelection(new Set(wanted.map((note) => note.id)));
    setFocused(wanted[0]!.id);
    reveal(wanted);
  }

  const showError = useEffectEvent(() => {
    if (target?.error) fail(target.error);
    else if (!open) gallery.current?.scrollTo?.({ top: 0 });
  });
  useEffect(() => {
    if (target) showError();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once per asking
  }, [target?.key]);

  /* What was being written goes on in the field. */
  const writing = useNoteDraft(boardId);
  const resume = useEffectEvent(() => {
    if (!pending && writing.draft.text)
      field.current?.focus({ preventScroll: true });
  });
  useEffect(() => {
    if (board) resume();
  }, [board]);

  const come = arriving.length
    ? list.filter((note) => arriving.includes(note.id))
    : [];
  if (come.length && open && view && body.w && lift !== "on") {
    setArriving([]);
    reveal(come, true);
  }

  const adding = useRef(false);
  const request = useRef<{ key: string; id: string }>(undefined);
  // Where the last note of this board's field went: the next goes beside it.
  const last = useRef(new Map<string, string>());
  const add = async () => {
    const text = draftBody(writing.draft);
    if (!text || adding.current) return;
    adding.current = true;
    // A retry of the same note is the same request.
    const { tags } = writing.draft;
    const key = JSON.stringify([boardId, text, tags]);
    if (request.current?.key !== key)
      request.current = { key, id: crypto.randomUUID() };
    try {
      const note = await whiteboardApi.add(
        boardId,
        text,
        {
          kind: "free",
          after: last.current.get(boardId) ?? null,
          view_width: open && body.w ? Math.round(body.w / shown.z) : null,
        },
        request.current.id,
        tags,
      );
      request.current = undefined;
      last.current.set(boardId, note.id);
      // Anything typed since then is the next note.
      if (draftBody(writing.current()) === text)
        writing.change({ text: "", picture: null, tags: [] });
      undo.did({ kind: "add", notes: [note] });
      setSelection(NONE);
      arrive(note);
      bring([note]);
      await wrote();
    } catch (error) {
      fail(failureText(error, "add the note"));
    } finally {
      adding.current = false;
    }
  };
  const arrive = (note: Note) => {
    if (!scratchpad) return setFresh({ id: note.id, fx: 0, fy: 8, soft: true });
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

  /* Notes put straight on the canvas: placed, pasted or dropped. */
  const point = (at: { clientX: number; clientY: number }) => {
    const rect = pane.current?.getBoundingClientRect();
    return {
      x: (at.clientX - (rect?.left ?? 0) - shown.x) / shown.z,
      y: (at.clientY - (rect?.top ?? 0) - shown.y) / shown.z,
    };
  };
  const placeAt = (x: number, y: number) => {
    edit.beginAt(boardId, x, y);
    setTool("select");
    setSelection(new Set([UNSAVED]));
  };
  const free = (): Place => ({
    kind: "free",
    after: null,
    view_width: Math.round(body.w / shown.z),
  });
  const put = async (text: string, at?: { x: number; y: number }) => {
    const note = await changes.add(
      boardId,
      text,
      at ? { kind: "at", x: Math.round(at.x), y: Math.round(at.y) } : free(),
    );
    if (!note) return;
    setSelection(new Set([note.id]));
    bring([note]);
  };
  const putPictures = async (
    sources: CaptureSource[],
    at?: { x: number; y: number },
  ) => {
    const pictures = sources.filter((source) =>
      typeof source === "string"
        ? PICTURE_FILE.test(source)
        : source.type.startsWith("image/"),
    );
    for (const [index, source] of pictures.entries()) {
      try {
        const attached = await attachments.upload(
          source,
          crypto.randomUUID(),
          () => {},
        );
        const uri = await attachments.uri(attached.id);
        await put(
          `![${fileName(source).replace(/[[\]]/g, "")}](${uri})`,
          at && { x: at.x + index * 20, y: at.y + index * 20 },
        );
      } catch (error) {
        fail(failureText(error, "add the picture"));
      }
    }
  };
  const dropFailure = useNativeFileDrop(pane, open && active, (paths, at) => {
    // A note being written takes its own drops.
    if (document.elementFromPoint?.(at.x, at.y)?.closest(".wb-writer")) return;
    void putPictures(paths, point({ clientX: at.x, clientY: at.y }));
  });
  useEffect(() => {
    if (dropFailure) statusLine.show({ message: dropFailure, tone: "error" });
  }, [dropFailure]); // eslint-disable-line react-hooks/exhaustive-deps -- once per failure
  const pasted = useEffectEvent((event: ClipboardEvent) => {
    const target = event.target as HTMLElement;
    if (
      event.defaultPrevented ||
      target.closest?.(typing) ||
      target.closest?.("[data-tabs-panel]") ||
      target.closest?.(overlays)
    )
      return;
    const files = [...(event.clipboardData?.files ?? [])].filter((file) =>
      file.type.startsWith("image/"),
    );
    const text = event.clipboardData?.getData("text/plain").trim();
    if (!files.length && !text) return;
    event.preventDefault();
    if (files.length) void putPictures(files);
    else void put(text!);
  });
  useEffect(() => {
    if (!active || !open || tabs.expanded) return;
    const listen = (event: ClipboardEvent) => pasted(event);
    window.addEventListener("paste", listen);
    return () => window.removeEventListener("paste", listen);
  }, [active, open, tabs.expanded]);
  const pasteAt = async (at: { x: number; y: number }) => {
    // No clipboard to read, or nothing in it: an empty note to paste into.
    const text = await navigator.clipboard
      ?.readText()
      .catch(() => "")
      .then((value) => value?.trim());
    if (text) await put(text, at);
    else placeAt(at.x, at.y);
  };

  /* Writing in place ends with a press anywhere else. */
  const writingId = edit.editing && (edit.editing.id ?? UNSAVED);
  const finishWriting = () => {
    // Leaving the editor hands over what it still holds.
    (document.activeElement as HTMLElement | null)?.blur();
    return edit.finish();
  };
  const pressed = useEffectEvent((event: PointerEvent) => {
    const target = event.target as HTMLElement;
    if (
      target.closest?.(`[data-note="${writingId}"]`) ||
      target.closest?.(overlays)
    )
      return;
    finishWriting();
  });
  useEffect(() => {
    if (!writingId) return;
    const listen = (event: PointerEvent) => pressed(event);
    document.addEventListener("pointerdown", listen, true);
    return () => document.removeEventListener("pointerdown", listen, true);
  }, [writingId]);
  const beginEdit = (id: string) => {
    const note = list.find((item) => item.id === id);
    if (!note) return;
    edit.begin(note);
    setSelection(new Set([id]));
  };

  const copy = (text: string, done: string, what: string) =>
    void writeClipboard(text).then((failure) =>
      statusLine.show(
        failure
          ? { message: `Could not copy ${what}: ${failure}`, tone: "error" }
          : { message: done },
      ),
    );
  const copyBoardLink = (id: string, title: string) =>
    copy(boardLink(id, title), "Copied the link", "the link");
  const copyLink = () => copyBoardLink(boardId, name ?? "Scratchpad");

  /* Boards. */
  const openNamed = (id: string) => {
    setPending(null);
    setSearch(null);
    onBoard(id);
  };
  const searchFor = (query: string | null) => {
    searchScroll.current = 0;
    setSearch(query);
  };
  /* A result keeps the search, for Back. */
  const openResult = (id: string, noteId?: string) => {
    setPending(noteId ?? null);
    setMarked(noteId ? { board: id, id: noteId, words: search!.trim() } : null);
    onBoard(id);
  };
  const moveNotes = async (ids: string[], target: MoveTarget) => {
    setMoving(null);
    const source = boardId;
    try {
      const moved = await whiteboardApi.move(ids, target);
      const step: Step = { kind: "move", moved };
      undo.did(step, source, moved.board_id);
      setSelection(NONE);
      await wrote();
      const what =
        moved.after.length === 1 ? "the note" : `${moved.after.length} notes`;
      statusLine.show({
        message: `Moved ${what} to ${moved.board_name}`,
        action: {
          label: "Open",
          run: () => {
            setPending(moved.after.map((place) => place.id));
            onBoard(moved.board_id);
          },
        },
        secondaryAction: {
          label: "Undo",
          run: () => undo.takeBack(step, source),
        },
      });
    } catch (error) {
      fail(failureText(error, "move the note"));
    }
  };
  /* Under the bar's ⋯, or where the right-click was. */
  const askWhere = (ids: readonly string[], at?: { x: number; y: number }) => {
    const rect = at
      ? new DOMRect(at.x, at.y, 0, 0)
      : pane.current
          ?.querySelector('.wb-selection [aria-label="More actions"]')
          ?.getBoundingClientRect();
    if (rect)
      setMoving({
        ids: [...ids],
        anchor: { rect, align: at ? "start" : "end" },
      });
  };
  const renameBoard = (id: string) => {
    const title = previews.value?.find((item) => item.board.id === id)?.board
      .name;
    setRenaming({ board: id, name: title ?? name ?? "" });
    if (id !== board) openNamed(id);
  };
  const newBoard = async () => {
    try {
      const made = await whiteboardApi.createBoard("Untitled board");
      await wrote();
      setRenaming({ board: made.id, name: made.name });
      openNamed(made.id);
    } catch (error) {
      fail(failureText(error, "create the board"));
    }
  };
  const saveName = () => {
    if (!renaming) return;
    setRenaming(null);
    const next = renaming.name.trim();
    if (!next || next === name) return;
    void whiteboardApi.renameBoard(renaming.board, next).then(
      () => wrote(),
      (error) => fail(failureText(error, "rename the board")),
    );
  };

  const selectAll = () => setSelection(new Set(list.map((note) => note.id)));
  const selected = list.filter((note) => selection.has(note.id));
  const editOf = (ids: readonly string[], patch: (note: Note) => object) =>
    changes.commit(
      list
        .filter((note) => ids.includes(note.id))
        .map((note) => ({ id: note.id, ...patch(note) }) as NoteChange),
    );
  const duplicate = async (ids: readonly string[]) => {
    const copies = await changes.duplicate([...ids]);
    if (!copies.length) return;
    setSelection(new Set(copies.map((note) => note.id)));
    bring(copies);
  };
  // What a board's filter leaves out.
  const faded = useMemo(
    () => (open ? leftOut(list, boardTags) : NONE),
    [open, boardTags, list],
  );
  const matches = list.filter((note) => !faded.has(note.id));
  // The line of filters takes its height off the canvas; notes stay put.
  const filterBoard = (next: string[]) => {
    const line = Number(next.length > 0) - Number(boardTags.length > 0);
    if (line) setView({ ...shown, y: shown.y - line * 44 });
    setBoardTags(next);
  };
  const tagSelected = (name: string, present: boolean) =>
    void changes.tag(boardId, [...selection], name, present);
  const trashNotes = (ids: readonly string[]) => {
    setSelection(NONE);
    setFocused(null);
    void trash.notes(ids, boardId);
  };
  const noteActions = (
    ids: readonly string[],
    at?: { x: number; y: number },
  ) => {
    const one = list.find((note) => note.id === ids[0]);
    return {
      count: ids.length,
      trash: () => trashNotes(ids),
      edit: () => one && beginEdit(one.id),
      color: () => {
        setSelected(new Set(ids));
        setColoring(true);
      },
      tags: () => {
        setSelection(new Set(ids));
        setPicking(true);
      },
      duplicate: () => void duplicate(ids),
      copyLink: () =>
        one && copy(noteLink(one.id, one.body), "Copied the link", "the link"),
      copyMarkdown: () =>
        one && copy(one.body, "Copied Markdown", "the Markdown"),
      share: () => share(ids),
      move: () => askWhere(ids, at),
      openChat: tabs.openChat,
      createTicket: () => {
        if (!one) return;
        setSelection(new Set([one.id]));
        work.createTicket(one);
      },
      createDocument: () => {
        if (!one) return;
        setSelection(new Set([one.id]));
        work.createDocument(one);
      },
    };
  };
  /* Everything on the board, groups included. */
  const fit = () => {
    const all = boxes(list);
    const groups = wells(
      list.map((note, index) => ({ ...note, box: all[index]! })),
    );
    glideTo(fitView([...all, ...groups.values()], body));
  };
  const groupRows = (ids: readonly string[]) => {
    const group = wholeGroup(list, new Set(ids));
    if (!group) return null;
    return {
      rename: () => arrangement.rename(group),
      ungroup: () => arrangement.ungroup(group),
    };
  };
  const ringed = wholeGroup(list, selection);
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
    const mod = event.metaKey || event.ctrlKey;
    const key = event.key.toLowerCase();
    // Selected words in the Chat keep ⌘L; otherwise it takes the selected notes.
    if (
      open &&
      mod &&
      key === "l" &&
      !event.shiftKey &&
      !event.altKey &&
      selection.size &&
      !window.getSelection()?.toString()
    ) {
      event.preventDefault();
      share([...selection]);
      return;
    }
    if (event.defaultPrevented) return;
    if (mod && key === "f" && !event.shiftKey && !event.altKey) {
      event.preventDefault();
      if (open) {
        setFinding("");
        setMarked(null);
      } else if (search === null) searchFor("");
      else searchInput.current?.focus();
      return;
    }
    if (!open && event.key === "Escape" && search !== null) {
      event.preventDefault();
      return searchFor(null);
    }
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
    const note = from.closest?.<HTMLElement>("[data-note]")?.dataset["note"];
    if (key === "a" && !mod && !event.altKey) {
      done();
      (open ? field : sheet).current?.focus({ preventScroll: true });
      return;
    }
    if (!open) return;
    // Buttons, menus and the sidebar keep their own keys.
    const onCanvas =
      from === document.body || Boolean(from.closest?.(".wb-canvas"));
    const ids = selection.size ? [...selection] : [];
    if (event.key === "F2" && !scratchpad) {
      done();
      setRenaming({ board: boardId, name: name ?? "" });
      return;
    }
    if (mod) {
      if (!onCanvas) return;
      if (key === "g") {
        done();
        arrangement.group();
      } else if (key === "a") {
        done();
        selectAll();
      } else if (key === "d" && ids.length) {
        done();
        void duplicate(ids);
      } else if (
        ids.length &&
        (event.key === "ArrowLeft" || event.key === "ArrowRight")
      ) {
        done();
        const by = event.key === "ArrowRight" ? 16 : -16;
        editOf(ids, (item) => ({
          width: Math.min(560, Math.max(160, item.width + by)),
        }));
      }
      return;
    }
    // A note's chips are buttons: Tab stops on each before it leaves the note,
    // and Enter and Space are theirs.
    const card = note ? from.closest<HTMLElement>("[data-note]") : null;
    const chips = [...(card?.querySelectorAll<HTMLElement>("button") ?? [])];
    const chip = chips.indexOf(from);
    if (chip >= 0 && (event.key === "Enter" || event.key === " ")) return;
    if (event.key === "Tab" && onCanvas) {
      const inner = event.shiftKey
        ? chip < 0
          ? undefined
          : (chips[chip - 1] ?? card!)
        : chips[chip + 1];
      if (inner) {
        done();
        inner.focus({ preventScroll: true });
        return;
      }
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
    } else if (
      event.key === "Enter" &&
      onCanvas &&
      (note || ids.length === 1)
    ) {
      done();
      beginEdit(note ?? ids[0]!);
    } else if (event.key.startsWith("Arrow") && onCanvas && !event.altKey) {
      // Alt with an arrow is Back and Forward on Windows.
      done();
      const step = event.shiftKey ? 32 : 8;
      const x = { ArrowLeft: -step, ArrowRight: step }[event.key] ?? 0;
      const y = { ArrowUp: -step, ArrowDown: step }[event.key] ?? 0;
      if (ids.length) editOf(ids, (item) => ({ x: item.x + x, y: item.y + y }));
      // With nothing selected the canvas moves, six times as far.
      else setView({ x: shown.x - x * 6, y: shown.y - y * 6, z: shown.z });
    } else if (key === "t" && ids.length) {
      done();
      setPicking(true);
    } else if (
      (key === "backspace" || key === "delete") &&
      onCanvas &&
      ids.length
    ) {
      done();
      trashNotes(ids);
    } else if (key === "l") {
      done();
      arrangement.toggle();
    } else if (key === "n") {
      done();
      setTool("note");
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
      if (marked) setMarked(null);
      else if (tool !== "select") setTool("select");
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
  // Where Scratchpad's dots lie. A named board has none, and writing these on
  // every move would restyle each of its notes.
  const dots =
    scratchpad || !open
      ? ({
          "--wb-x": `${shown.x}px`,
          "--wb-y": `${shown.y}px`,
          "--wb-z": shown.z,
          ...(from && { "--wb-from": from }),
        } as React.CSSProperties)
      : undefined;
  const editing = open ? edit.editing : null;
  // A note that is being written and not yet saved is on the canvas too.
  const drawn = useMemo(
    () =>
      editing && !editing.id
        ? [
            ...list,
            {
              id: UNSAVED,
              board_id: boardId,
              body: editing.pictures,
              tags: editing.tags,
              x: editing.x,
              y: editing.y,
              width: 240,
              color: null,
              created_at: "",
            },
          ]
        : list,
    [boardId, editing, list],
  );
  const { openChat } = tabs;
  const openOrigin = useCallback(
    (chatId: string) => openChat(chatId, "Chat"),
    [openChat],
  );
  const writer = editing && {
    id: editing.id ?? UNSAVED,
    pictures: editing.pictures,
    text: editing.text,
    onChange: edit.type,
    tags: editing.id
      ? (list.find((note) => note.id === editing.id)?.tags ?? [])
      : editing.tags,
    onTag: (tag: string) =>
      editing.id
        ? void changes.tag(boardId, [editing.id], tag, true)
        : edit.tag(tag),
    onDone: () => {
      const id = editing.id;
      const saving = finishWriting();
      const stay = (noteId: string) => {
        wantFocus.current = true;
        setFocused(noteId);
      };
      if (id) return stay(id);
      // A note left empty is gone.
      if (!saving) return setSelection(NONE);
      void saving.then((note) => {
        if (!note) return;
        // Unless something else was picked while it saved.
        setSelected((now) =>
          now.size && !now.has(UNSAVED) ? now : new Set([note.id]),
        );
        stay(note.id);
      });
    },
  };
  const count = list.length;
  const canvasMenu = () =>
    aimed.ids.length ? (
      <NoteMenuRows
        ids={aimed.ids}
        full
        actions={noteActions(aimed.ids, aimed.client)}
        group={groupRows(aimed.ids)}
      />
    ) : (
      <CanvasMenuRows
        onNew={() => placeAt(aimed.point.x, aimed.point.y)}
        onPaste={() => void pasteAt(aimed.point)}
        onSelectAll={selectAll}
        onZoomIn={() => zoom(shown.z * ZOOM.step)}
        onZoomOut={() => zoom(shown.z / ZOOM.step)}
        onActualSize={() => zoom(1)}
        onFit={fit}
      />
    );
  const aim = (event: React.MouseEvent) => {
    const at = (element: Element | null) =>
      element?.closest<HTMLElement>("[data-note]")?.dataset["note"];
    // A menu opened from the keyboard is aimed at the focused note.
    const id =
      at(event.target as Element) ??
      (event.button === 2 ? undefined : at(document.activeElement));
    const group = (event.target as Element).closest<HTMLElement>("[data-group]")
      ?.dataset["group"];
    // A menu that moves to stay in the window keeps what it is aimed at.
    if (menuOpen && !id && event.button !== 2) return;
    setAimed({
      ids: group
        ? arrangement.members(group).map((note) => note.id)
        : !id
          ? []
          : selection.has(id)
            ? [...selection]
            : [id],
      point: point(event),
      client: { x: event.clientX, y: event.clientY },
    });
  };
  const renamed = renaming?.board === boardId ? renaming : null;
  const workspace = (
    <div
      ref={frameRef}
      className="main-object-workspace"
      // ⌘L takes the selected notes, not a hint about selecting text.
      data-takes-add-to-chat={active && open && selection.size ? "" : undefined}
      data-tabs-expanded={tabs.expanded ? "" : undefined}
      onFocus={tabs.rememberFocus}
    >
      <div ref={main} className="main-object-main" inert={tabs.expanded}>
        {open ? (
          <PaneHeader
            title={name ?? ""}
            {...(!scratchpad && {
              titleEditor: renamed ? (
                <input
                  className="wb-name"
                  aria-label="Board name"
                  autoFocus
                  value={renamed.name}
                  onFocus={(event) => event.target.select()}
                  onChange={(event) =>
                    setRenaming({ board: boardId, name: event.target.value })
                  }
                  onBlur={saveName}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") saveName();
                    else if (event.key === "Escape") {
                      event.stopPropagation();
                      setRenaming(null);
                    }
                  }}
                />
              ) : (
                <h1
                  data-slot="pane-heading"
                  onDoubleClick={() =>
                    setRenaming({ board: boardId, name: name ?? "" })
                  }
                >
                  {name}
                </h1>
              ),
            })}
            count={
              notes.value &&
              count > 0 && (
                <Count>
                  {boardTags.length ? `${matches.length} of ${count}` : count}
                </Count>
              )
            }
            leading={
              <ReturnCrumb
                origin="Whiteboards"
                iconOnly={slim}
                arrowSize={14}
                onReturn={() => onBoard(null)}
              />
            }
            actions={
              <BoardActions
                compact={body.w < 620}
                slim={slim}
                onStartChat={tabs.startChat}
                controls={tabs.controls}
                find={
                  <FindOnBoard
                    query={finding}
                    onQuery={(query) => {
                      setFinding(query);
                      if (query === "") setMarked(null);
                    }}
                    notes={list}
                    slim={slim}
                    onChoose={(note, words) => {
                      setFinding(null);
                      setSelection(new Set([note.id]));
                      setMarked({ board: boardId, id: note.id, words });
                      wantFocus.current = true;
                      setFocused(note.id);
                      reveal([note]);
                    }}
                  />
                }
                filter={
                  <TagFilterButton
                    notes={list}
                    on={boardTags}
                    onChange={filterBoard}
                  />
                }
              >
                <BoardMenuRows
                  {...(!scratchpad && { todayId: boardId })}
                  onTrash={
                    scratchpad
                      ? undefined
                      : () => void trash.board(boardId, name ?? "")
                  }
                  onRename={
                    scratchpad
                      ? undefined
                      : () => setRenaming({ board: boardId, name: name ?? "" })
                  }
                  onSelectAll={selectAll}
                  onCopy={copyLink}
                />
              </BoardActions>
            }
          />
        ) : (
          <PaneHeader
            title="Whiteboards"
            {...(search !== null && {
              titleEditor: (
                <SearchField
                  query={search}
                  tags={galleryTags}
                  onQuery={searchFor}
                  onClose={() => searchFor(null)}
                  input={searchInput}
                />
              ),
            })}
            count={
              search === null &&
              boards.value &&
              !galleryTags.length && <Count>{boards.value.length}</Count>
            }
            actions={
              <>
                {search === null && (
                  <IconButton
                    label="Search boards and notes"
                    shortcut={chordKeys("F")}
                    onClick={() => searchFor("")}
                  >
                    <DesktopIcon name="Search" />
                  </IconButton>
                )}
                <TagFilterButton on={galleryTags} onChange={setGalleryTags} />
                <GalleryMore onTrash={() => onBoard(TRASH)} />
                <span className="wb-new">
                  <Button
                    variant="default"
                    size="sm"
                    onClick={() => void newBoard()}
                  >
                    <DesktopIcon name="Plus" size="inherit" />
                    <span>New board</span>
                  </Button>
                </span>
              </>
            }
          />
        )}
        {open ? (
          <TagFilterLine
            on={boardTags}
            onChange={filterBoard}
            select={{
              count: matches.length,
              run: () => setSelection(new Set(matches.map((note) => note.id))),
            }}
          />
        ) : (
          <TagFilterLine on={galleryTags} onChange={setGalleryTags} />
        )}
        <div
          className="wb-body"
          ref={(node) => {
            bodyRef.current = node;
            pane.current = node;
          }}
          data-size={size}
          data-plain={(open && !scratchpad) || undefined}
          data-lift={lift ?? undefined}
          data-glide={glide || undefined}
          onFocus={(event) => {
            const note = (event.target as HTMLElement).dataset.note;
            if (note) setFocused(note);
          }}
          onDoubleClick={(event) => {
            const target = event.target as HTMLElement;
            if (!open || tool !== "select") return;
            const note = target.closest<HTMLElement>(".wb-canvas [data-note]");
            if (note) return beginEdit(note.dataset.note!);
            const group = target.closest<HTMLElement>("[data-group]");
            if (group) return arrangement.rename(group.dataset.group!);
            if (!target.classList.contains("react-flow__pane")) return;
            const at = point(event);
            placeAt(at.x - 20, at.y - 22);
          }}
          onDragOver={(event) => {
            if (open && event.dataTransfer.types.includes("Files"))
              event.preventDefault();
          }}
          onDrop={(event) => {
            if (!open || !event.dataTransfer.files.length) return;
            if ((event.target as HTMLElement).closest(".wb-writer")) return;
            event.preventDefault();
            void putPictures([...event.dataTransfer.files], point(event));
          }}
        >
          {!open && search?.trim() ? (
            <SearchResults
              query={search}
              slim={slim}
              tags={galleryTags}
              scrollRef={searchScroll}
              onBoard={openResult}
              onNote={openResult}
              onClear={() => {
                searchFor("");
                searchInput.current?.focus();
              }}
            />
          ) : null}
          <div
            className="wb-gallery"
            ref={gallery}
            inert={!open && Boolean(search?.trim())}
          >
            {failed?.failure ? (
              <FailureState
                failure={failed.failure}
                onRetry={() => void failed.retry()}
              />
            ) : !open && galleryTags.length > 0 ? (
              <TaggedRows
                tags={galleryTags}
                onClear={() => setGalleryTags([])}
                onOpen={(note) => {
                  setPending(note.id);
                  onBoard(note.board_id);
                }}
              />
            ) : (
              <>
                <section
                  className="wb-pad"
                  aria-label={open ? `${name} notes` : "Scratchpad"}
                >
                  <ContextMenuTarget
                    label={
                      !open
                        ? "Scratchpad actions"
                        : aimed.ids.length
                          ? "Note actions"
                          : "Board"
                    }
                    ring="card"
                    onOpenChange={setMenuOpen}
                    menu={
                      open
                        ? canvasMenu
                        : () => (
                            <CardMenuRows
                              onOpen={() => openScratchpad()}
                              onCopy={copyLink}
                            />
                          )
                    }
                  >
                    <div
                      className="wb-desk"
                      style={dots}
                      onContextMenuCapture={open ? aim : undefined}
                      onPointerDownCapture={() => setMarked(null)}
                    >
                      <NoteCanvas
                        notes={drawn}
                        view={shown}
                        onView={setView}
                        mode={open ? tool : "card"}
                        aimed={
                          menuOpen
                            ? new Set(
                                aimed.ids.filter((id) => !selection.has(id)),
                              )
                            : NONE
                        }
                        writer={writer}
                        dimmed={faded}
                        links={work.byNote}
                        onOpenLink={tabs.openRecord}
                        onPlace={(event) => {
                          const at = point(event);
                          placeAt(at.x - 120, at.y - 22);
                        }}
                        onShow={changes.show}
                        onMoved={changes.commit}
                        {...(open && {
                          going,
                          onOrigin: openOrigin,
                        })}
                        selection={selection}
                        onSelection={setSelection}
                        focused={focused}
                        fresh={fresh}
                        heights={heights}
                        marked={
                          open && marked?.board === boardId ? marked : null
                        }
                        onHeights={(measured) =>
                          setHeights((now) => new Map([...now, ...measured]))
                        }
                        onOpen={(noteId) => openScratchpad(noteId ?? undefined)}
                        groups={arrangement.groups}
                        naming={open ? arrangement.naming : null}
                        onNamed={arrangement.named}
                        onConnect={arrangement.connect}
                        onDrawn={(ids) =>
                          ids.length ? arrangement.make(ids) : setTool("select")
                        }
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
                            <CardMenuRows
                              onOpen={() => openScratchpad()}
                              onCopy={copyLink}
                            />
                          </DropdownMenuContent>
                        </DropdownMenu>
                        <IconButton
                          label="Open Scratchpad"
                          tooltipLabel="Open"
                          size="icon-compact"
                          onClick={() => openScratchpad()}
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
                    {previews.value && previews.value.length > 0 && (
                      <BoardCards
                        boards={previews.value}
                        size={size}
                        onOpen={openNamed}
                        onRename={renameBoard}
                        onTrash={(id, title) => void trash.board(id, title)}
                        onCopy={copyBoardLink}
                      />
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
              empty={notes.value?.length === 0 && !editing}
              selected={selected}
              coloring={coloring}
              onColoring={setColoring}
              onColor={(color) => {
                setColoring(false);
                editOf([...selection], () => ({ color }));
              }}
              actions={noteActions([...selection])}
              arrangement={arrangement}
              ringed={ringed}
              group={groupRows([...selection])}
              quiet={Boolean(editing) || Boolean(work.editor)}
              tagging={(button) => (
                <NoteTagPicker
                  notes={selected}
                  open={picking}
                  onOpenChange={setPicking}
                  onToggle={tagSelected}
                >
                  {button}
                </NoteTagPicker>
              )}
              boxes={boxes}
              view={shown}
              size={body}
              field={<BoardField key={boardId} input={field} {...written} />}
            />
          )}
        </div>
      </div>
      {moving && (
        <MoveList
          anchor={moving.anchor}
          current={boardId}
          onPick={(target) => void moveNotes(moving.ids, target)}
          onClose={() => setMoving(null)}
        />
      )}
      {tabs.panel}
      {work.editor}
    </div>
  );
  return (
    <AttachmentOpenInPane value={active ? tabs.openAttachment : null}>
      {workspace}
    </AttachmentOpenInPane>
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
  slim,
  onStartChat,
  controls,
  find,
  filter,
  children,
}: {
  find: React.ReactNode;
  compact: boolean;
  slim: boolean;
  onStartChat: () => void;
  controls: React.ComponentProps<typeof MainObjectHeaderControls>;
  /** The tag filter. */
  filter: React.ReactNode;
  /** The ⋯ menu's rows. */
  children: React.ReactNode;
}) {
  // The line sits 68px off the bottom, over the field; 64px at 480.
  useStatusLineInset(slim ? 56 : 60);
  return (
    <>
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
      {find}
      {filter}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <IconButton label="Board actions" tooltipLabel="More">
            <DesktopIcon name="MoreHorizontal" />
          </IconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-64">
          {children}
        </DropdownMenuContent>
      </DropdownMenu>
      <MainObjectHeaderControls {...controls} />
    </>
  );
}
