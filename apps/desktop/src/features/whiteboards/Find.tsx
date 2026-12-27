import { useState, type RefObject } from "react";
import { Button } from "@/components/ui/button";
import { ChoiceList } from "@/components/ui/choice-list";
import {
  Command,
  CommandEmpty,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { TagChips } from "./NoteTags";
import { compactAgo } from "@/lib/format";
import { plainText } from "@/lib/plain-text";
import { skip, useRead } from "@/lib/workspace-reads";
import {
  boardNotesRead,
  boardPreviewsRead,
  boardsRead,
  SCRATCHPAD_BOARD_ID,
  searchRead,
  type MoveTarget,
  type Note,
} from "./api";
import { readingOrder } from "./board-view";
import { chordKeys } from "./chord";
import { Marked } from "./marked";
import "./find.css";

/** What is listed: the gallery's tag filter keeps the notes that have all. */
function useMatches(query: string, tags: readonly string[]) {
  const found = useRead(searchRead, query.trim() || skip, {
    keepPreviousData: true,
  });
  const listed = found.value && {
    boards: found.value.boards,
    notes: found.value.notes.filter((note) =>
      tags.every((tag) => note.tags.includes(tag)),
    ),
  };
  return { ...found, listed };
}

/** The gallery's search, in the title's place. */
export function SearchField({
  query,
  tags,
  onQuery,
  onClose,
  input,
}: {
  query: string;
  tags: readonly string[];
  onQuery: (query: string) => void;
  onClose: () => void;
  input: RefObject<HTMLInputElement | null>;
}) {
  const { listed } = useMatches(query, tags);
  return (
    <label className="wb-search">
      <DesktopIcon name="Search" size={16} />
      <input
        ref={input}
        aria-label="Search boards and notes"
        placeholder="Search boards and notes…"
        autoFocus
        value={query}
        onChange={(event) => onQuery(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Escape") return;
          event.stopPropagation();
          onClose();
        }}
      />
      {query.trim() && listed && (
        <span className="wb-search-count">
          {listed.boards.length + listed.notes.length}
        </span>
      )}
      <IconButton label="Close search" size="icon-compact" onClick={onClose}>
        <DesktopIcon name="X" size={16} />
      </IconButton>
    </label>
  );
}

const ago = (at: string) => {
  const age = compactAgo(at);
  return <time dateTime={at}>{age === "now" ? "Now" : age}</time>;
};

/** In a narrow window a row starts late enough to show the words. */
const late = (text: string, words: string) => {
  const hit = text.toLowerCase().indexOf(words.trim().toLowerCase());
  return hit > 36 ? `…${text.slice(text.indexOf(" ", hit - 26) + 1)}` : text;
};

/** The boards and notes that have the words. */
export function SearchResults({
  query,
  slim,
  tags,
  scrollRef,
  onBoard,
  onNote,
  onClear,
}: {
  query: string;
  slim: boolean;
  /** The gallery's tag filter: a note has all of them. */
  tags: readonly string[];
  /** Where the rows were left, for the way back. */
  scrollRef: RefObject<number>;
  onBoard: (boardId: string) => void;
  onNote: (boardId: string, noteId: string) => void;
  onClear: () => void;
}) {
  const found = useMatches(query, tags);
  const value = found.listed;
  if (value === undefined)
    return found.failure ? (
      <div className="wb-rows wb-results">
        <FailureState
          failure={found.failure}
          onRetry={() => void found.retry()}
        />
      </div>
    ) : (
      <div className="wb-rows wb-results" aria-busy="true" />
    );
  if (!value.boards.length && !value.notes.length)
    return (
      <div className="wb-rows-none wb-results">
        <EmptyState
          icon={<DesktopIcon name="SearchX" size={20} />}
          title={`Nothing matches “${query.trim()}”`}
          description="Search looks at board names and the text of every note."
          action={
            <Button variant="outline" size="compact" onClick={onClear}>
              Clear search
            </Button>
          }
        />
      </div>
    );
  return (
    <div
      className="wb-rows wb-results"
      ref={(node) => {
        if (node) node.scrollTop = scrollRef.current;
      }}
      onScroll={(event) => {
        scrollRef.current = event.currentTarget.scrollTop;
      }}
    >
      {value.boards.length > 0 && (
        <h2>
          Boards <span>{value.boards.length}</span>
        </h2>
      )}
      {value.boards.map((board) => (
        <button
          type="button"
          className="wb-row"
          key={board.id}
          onClick={() => onBoard(board.id)}
        >
          <DesktopIcon name="Whiteboard" size={14} />
          <span className="wb-row-text">
            <Marked text={board.name} words={query} />
          </span>
          <span className="wb-row-board">
            {`${board.count} ${board.count === 1 ? "note" : "notes"}`}
          </span>
          {ago(board.changed_at)}
        </button>
      ))}
      {value.notes.length > 0 && (
        <h2>
          Notes <span>{value.notes.length}</span>
        </h2>
      )}
      {value.notes.map((note) => (
        <button
          type="button"
          className="wb-row"
          key={note.id}
          onClick={() => onNote(note.board_id, note.id)}
        >
          <DesktopIcon name="Note" size={14} />
          <span className="wb-row-text">
            <Marked
              text={slim ? late(note.line, query) : note.line}
              words={query}
            />
          </span>
          {/* An untagged row keeps the chips' gap, as the design does. */}
          {!slim &&
            (note.tags.length ? <TagChips tags={note.tags} /> : <span />)}
          <span className="wb-row-board">{note.board}</span>
          {ago(note.changed_at)}
        </button>
      ))}
    </div>
  );
}

/** The line of a note that has the words, or its first one. */
function lineOf(body: string, needle: string) {
  const lines = body
    .split("\n")
    .map((line) => plainText(line.replace(/^\s*[-*]\s+/, "")))
    .filter(Boolean);
  return lines.find((line) => line.toLowerCase().includes(needle)) ?? lines[0];
}

/** Mounted only while Find is open: it reads the text of every note. */
function FindList({
  query,
  onQuery,
  notes,
  onChoose,
}: {
  query: string;
  onQuery: (query: string) => void;
  notes: readonly Note[];
  onChoose: (note: Note, words: string) => void;
}) {
  const words = query.trim();
  const needle = words.toLowerCase();
  const found = readingOrder(notes).filter((note) =>
    plainText(note.body).toLowerCase().includes(needle),
  );
  return (
    <div className="wb-look">
      <Command data-choice-size="default" shouldFilter={false} loop>
        <CommandInput
          aria-label="Find on this board"
          placeholder="Find on this board…"
          autoFocus
          value={query}
          onValueChange={onQuery}
        />
        <CommandList aria-label="Notes">
          <CommandEmpty>No note here says “{words}”.</CommandEmpty>
          {found.map((note) => (
            <CommandItem
              key={note.id}
              value={note.id}
              onSelect={() => onChoose(note, words)}
            >
              <i className="wb-pin" data-color={note.color ?? undefined}>
                <DesktopIcon name="Note" size={14} />
              </i>
              <span>
                <Marked
                  text={lineOf(note.body, needle) ?? "Image"}
                  words={words}
                />
              </span>
            </CommandItem>
          ))}
        </CommandList>
      </Command>
    </div>
  );
}

/** The open board's Find: its header button and the list under it. */
export function FindOnBoard({
  query,
  onQuery,
  notes,
  slim,
  onChoose,
}: {
  /** Null while it is closed. */
  query: string | null;
  onQuery: (query: string | null) => void;
  notes: readonly Note[];
  slim: boolean;
  onChoose: (note: Note, words: string) => void;
}) {
  const [chose, setChose] = useState(false);
  return (
    <Popover
      open={query !== null}
      onOpenChange={(open) => {
        setChose(false);
        onQuery(open ? "" : null);
      }}
    >
      <PopoverTrigger asChild>
        <IconButton
          label="Find on this board"
          tooltipLabel="Find"
          shortcut={chordKeys("F")}
        >
          <DesktopIcon name="Search" />
        </IconButton>
      </PopoverTrigger>
      <PopoverContent
        variant="list"
        align="end"
        alignOffset={slim ? -20 : 0}
        aria-label="Find on this board"
        // The chosen note takes the focus, not the button.
        onCloseAutoFocus={(event) => {
          if (chose) event.preventDefault();
        }}
        onKeyDown={(event) => {
          if ((event.metaKey || event.ctrlKey) && event.key === "f") {
            event.preventDefault();
            onQuery(null);
          }
        }}
      >
        <FindList
          query={query ?? ""}
          onQuery={onQuery}
          notes={notes}
          onChoose={(note, words) => {
            setChose(true);
            onChoose(note, words);
          }}
        />
      </PopoverContent>
    </Popover>
  );
}

/** Where the move list hangs: under the bar's ⋯, or at a right-click. */
export type MoveAnchor = { rect: DOMRect; align: "start" | "end" };

/** The boards notes can move to, and the one the move can make. */
export function MoveList({
  anchor,
  current,
  onPick,
  onClose,
}: {
  anchor: MoveAnchor;
  current: string;
  onPick: (target: MoveTarget) => void;
  onClose: () => void;
}) {
  const boards = useRead(boardsRead, null).value ?? [];
  const previews = useRead(boardPreviewsRead, null).value;
  const scratchpad = useRead(boardNotesRead, SCRATCHPAD_BOARD_ID).value;
  const count = (id: string) =>
    id === SCRATCHPAD_BOARD_ID
      ? scratchpad?.length
      : previews?.find((item) => item.board.id === id)?.count;
  return (
    <Popover open onOpenChange={(open) => !open && onClose()}>
      <PopoverAnchor
        virtualRef={{
          current: { getBoundingClientRect: () => anchor.rect },
        }}
      />
      <PopoverContent
        variant="list"
        align={anchor.align}
        sideOffset={anchor.align === "end" ? 8 : 0}
        aria-label="Move to board"
        // The menu it came from hands focus back as it closes.
        onFocusOutside={(event) => event.preventDefault()}
      >
        <div className="wb-move-list">
          <ChoiceList
            label="Boards"
            searchPlaceholder="Search boards…"
            groups={boards
              .filter((board) => board.id !== current)
              .map((board) => ({
                value: board.id,
                label: board.name,
                icon: (
                  <DesktopIcon
                    name={
                      board.id === SCRATCHPAD_BOARD_ID ? "Note" : "Whiteboard"
                    }
                    size={14}
                  />
                ),
                meta: count(board.id) || undefined,
              }))}
            onSelect={(id) => onPick({ kind: "board", id })}
            create={(name) => onPick({ kind: "new", name })}
            canCreate={(name) =>
              !boards.some(
                (board) => board.name.toLowerCase() === name.toLowerCase(),
              )
            }
            empty={null}
          />
        </div>
      </PopoverContent>
    </Popover>
  );
}
