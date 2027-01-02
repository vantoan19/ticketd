import {
  memo,
  useCallback,
  useDeferredValue,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  type ClipboardEvent,
  type ComponentProps,
  type CSSProperties,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
  type RefObject,
} from "react";
import { TextWrap } from "@/lib/icons";
import { CsvSheet } from "./CsvSheet";
import { Sheets } from "@/features/artifacts/sheet/Sheets";
import { parseCsv } from "./csv-table";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { attachments } from "@/lib/api/attachments";
import type { StageSource } from "./stage-source";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { matchesShortcut } from "@/lib/shortcuts";
import { setPreference, usePreferences } from "@/lib/preferences";
import { formatSize } from "./format-size";
import type { StageKeys } from "./PdfStage";
import { ViewBar, ViewBarGroup } from "./ViewBar";
import {
  highlightedCode,
  useSyntaxHighlighting,
} from "@/features/markdown/use-syntax-highlighting";
import {
  BLOCK_LINES,
  HANG,
  LINE_HEIGHT,
  MAX_LINES,
  blockAt,
  blockTops,
  estimateBlocks,
  findMatches,
  firstMatchFrom,
  lastLines,
  parseLines,
  rowsOf,
  searchIndex,
  selectionText,
  type Match,
  type Position,
  type SearchIndex,
} from "./text-lines";

type Scope = {
  total_bytes: number;
  shown_bytes: number;
  partial: boolean;
  logStart?: number;
};
type Loaded =
  | {
      key: string;
      index: SearchIndex;
      dropped: number;
      firstLine: number;
      scope: Scope;
    }
  | { key: string; failure: FailureDescription };

export type TextLineActions = {
  action: (line: number, text: string) => ReactNode;
  editor: (line: number, text: string) => ReactNode;
};

/** The line number column, the right padding, and the line above a partial log. */
const GUTTER = 64;
/** The space around a line number, inside the gutter: 8px before it and 12px after. */
const GUTTER_PADDING = 20;
const RIGHT_PADDING = 16;
const SCOPE_LINE = 36;
/** Room under the last line for the view bar. */
const BAR_CLEARANCE = 72;
const PROBE_CHARS = 64;
const FALLBACK_CHAR_WIDTH = 7.8;

/**
 * A log or text file (DESIGN.md section 10): every line, numbered, in a stage that
 * draws only the lines near the view, with Wrap lines and Find in the view bar.
 * The text is one bounded read of the stored snapshot, whole up to 20 MB and
 * otherwise its end, with a line above it that says which.
 */
export function TextStage({
  workspace,
  content,
  file,
  scope,
  attempt,
  onRetry,
  scrollerRef,
  keysRef,
  reachable,
  dismissFind,
  lineJump,
  language,
  views,
  editedLines,
  lineActions,
  onCellComment,
  showEarlier,
  newerLines,
}: StageSource<string> & {
  scope: Scope;
  /** Bumped by Retry: the text is read again. */
  attempt: number;
  onRetry: () => void;
  /** The scrolling stage this draws into. */
  scrollerRef: RefObject<HTMLElement | null>;
  keysRef: StageKeys;
  /** The text takes a Tab stop itself (where the stage is not already one). */
  reachable: boolean;
  dismissFind?: Ref<() => boolean> | undefined;
  lineJump?: { line: number; id: number | undefined } | undefined;
  language?: string | undefined;
  views?: ReactNode;
  editedLines?: ReadonlySet<number> | undefined;
  lineActions?: TextLineActions | undefined;
  onCellComment?: ComponentProps<typeof Sheets>["onComment"];
  showEarlier?: ReactNode;
  newerLines?: boolean | undefined;
}) {
  const key = `${workspace}/${file.id}/${attempt}`;
  const { total_bytes, shown_bytes, partial, logStart } = scope;
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  useEffect(() => {
    let active = true;
    // A log's end keeps the file's own numbers: core says how many lines it cut.
    Promise.all([
      content === undefined ? attachments.text(workspace, file.id) : content,
      partial && workspace !== undefined
        ? attachments.textFirstLine(workspace, file.id)
        : 1,
    ]).then(
      ([text, firstLine]) => {
        if (!active) return;
        const { text: shown, dropped } = lastLines(text, MAX_LINES);
        setLoaded({
          key,
          index: searchIndex(shown, parseLines(shown)),
          dropped,
          firstLine,
          scope: {
            total_bytes,
            shown_bytes,
            partial,
            ...(logStart !== undefined && { logStart }),
          },
        });
      },
      (reason: unknown) => {
        if (active)
          setLoaded({ key, failure: describeFailure(reason, "read the file") });
      },
    );
    return () => {
      active = false;
    };
  }, [
    key,
    workspace,
    content,
    file.id,
    total_bytes,
    shown_bytes,
    partial,
    logStart,
  ]);
  const current = loaded?.key === key ? loaded : null;
  if (!current)
    return (
      <div
        role="status"
        aria-label="Loading preview"
        className="attachment-preview-loading"
      >
        <Skeleton className="h-full w-full" />
      </div>
    );
  if ("failure" in current)
    return <FailureState failure={current.failure} onRetry={onRetry} />;
  return (
    <TextViews
      key={key}
      name={file.display_name}
      index={current.index}
      dropped={current.dropped}
      firstLine={current.firstLine}
      scope={current.scope}
      scrollerRef={scrollerRef}
      keysRef={keysRef}
      reachable={reachable}
      dismissFind={dismissFind}
      lineJump={lineJump}
      language={language}
      views={views}
      editedLines={editedLines}
      lineActions={lineActions}
      onCellComment={onCellComment}
      showEarlier={showEarlier}
      newerLines={newerLines}
    />
  );
}

/**
 * A CSV file read whole opens as a table, with its text one click (or Find) away;
 * every other file is its lines.
 */
function TextViews({
  onCellComment,
  ...props
}: Omit<ComponentProps<typeof TextLines>, "startFinding"> & {
  onCellComment?: ComponentProps<typeof Sheets>["onComment"];
}) {
  const { name, index, scope, keysRef } = props;
  const table = useMemo(
    () =>
      !scope.partial && /\.(csv|tsv)$/i.test(name)
        ? parseCsv(index.text)
        : null,
    [name, index, scope.partial],
  );
  const sheets = useMemo(
    () =>
      table && [
        {
          name: name.replace(/\.[^.]+$/, ""),
          rows: [table.head, ...table.rows],
          truncated: false,
          drawings: false,
        },
      ],
    [name, table],
  );
  const [view, setView] = useState<"table" | "text" | "find">("table");
  const sheet = table !== null && view === "table";
  useEffect(() => {
    if (!sheet) return;
    keysRef.current = (event: KeyboardEvent) => {
      if (event.altKey || event.defaultPrevented) return;
      if (!matchesShortcut(event, "attachments-find")) return;
      event.preventDefault();
      setView("find");
    };
    return () => {
      keysRef.current = null;
    };
  }, [sheet, keysRef]);
  if (!table) return <TextLines {...props} />;
  const views = (
    <ViewBarGroup label="View">
      {(["Table", "Text"] as const).map((label) => (
        <Button
          key={label}
          variant="ghost"
          size="compact"
          aria-pressed={sheet === (label === "Table")}
          onClick={() => setView(label === "Table" ? "table" : "text")}
        >
          {label}
        </Button>
      ))}
      <span className="view-bar-of">
        {table.rows.length.toLocaleString()} rows · {table.head.length} columns
      </span>
    </ViewBarGroup>
  );
  return sheet && sheets && onCellComment ? (
    <>
      <Sheets name={name} sheets={sheets} onComment={onCellComment} />
      <ViewBar label="Table">{views}</ViewBar>
    </>
  ) : sheet ? (
    <CsvSheet name={name} table={table} views={views} />
  ) : (
    <TextLines {...props} views={views} startFinding={view === "find"} />
  );
}

function TextLines({
  views,
  editedLines,
  lineActions,
  startFinding = false,
  name,
  index,
  dropped,
  firstLine,
  scope,
  scrollerRef,
  keysRef,
  reachable,
  dismissFind,
  lineJump,
  language,
  showEarlier,
  newerLines,
}: {
  name: string;
  index: SearchIndex;
  /** Lines before the first one shown, when the file has too many to draw. */
  dropped: number;
  /** The file's own number of the first line of the text (after a long log's cut). */
  firstLine: number;
  scope: Scope;
  scrollerRef: RefObject<HTMLElement | null>;
  keysRef: StageKeys;
  reachable: boolean;
  dismissFind?: Ref<() => boolean> | undefined;
  lineJump?: { line: number; id: number | undefined } | undefined;
  language?: string | undefined;
  /** Alternate views of this file, such as a table or rendered page. */
  views?: ReactNode;
  editedLines?: ReadonlySet<number> | undefined;
  lineActions?: TextLineActions | undefined;
  showEarlier?: ReactNode;
  newerLines?: boolean | undefined;
  /** Find was asked for from the table: it opens with the text. */
  startFinding?: boolean;
}) {
  const { lines } = index.parsed;
  const wrap = usePreferences().attachmentWrap;
  const listRef = useRef<HTMLDivElement>(null);
  const layoutAnchor = useRef<{ line: number; offset: number } | null>(null);
  const probeRef = useRef<HTMLSpanElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [scrollTop, setScrollTop] = useState(0);
  const [charWidth, setCharWidth] = useState(FALLBACK_CHAR_WIDTH);
  // 64px, wider when the last number (a long log's end can reach millions) needs it.
  const gutter = Math.max(
    GUTTER,
    Math.ceil(String(firstLine + dropped + lines.length).length * charWidth) +
      GUTTER_PADDING,
  );
  const note = newerLines
    ? "More lines are available."
    : scopeNote(scope, lines.length, dropped);
  const origin = note ? SCOPE_LINE : 0;

  // The stage's size, its scroll position, and the width of one character.
  useLayoutEffect(() => {
    const stage = scrollerRef.current;
    if (!stage) return;
    const measure = () => {
      layoutAnchor.current = viewAnchor(stage, listRef.current);
      setSize({ width: stage.clientWidth, height: stage.clientHeight });
      const probe = probeRef.current?.getBoundingClientRect().width ?? 0;
      if (probe > 0) setCharWidth(probe / PROBE_CHARS);
    };
    measure();
    let frame = 0;
    const onScroll = () => {
      if (!frame)
        frame = requestAnimationFrame(() => {
          frame = 0;
          layoutAnchor.current = viewAnchor(stage, listRef.current);
          setScrollTop(stage.scrollTop);
        });
    };
    stage.addEventListener("scroll", onScroll, { passive: true });
    const observer =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(measure);
    observer?.observe(stage);
    // The mono font may arrive after the first measure.
    void document.fonts?.ready.then(measure);
    return () => {
      stage.removeEventListener("scroll", onScroll);
      observer?.disconnect();
      if (frame) cancelAnimationFrame(frame);
    };
  }, [scrollerRef]);

  // Heights: an estimate for every block, replaced by the real height of those drawn.
  const columns = Math.max(
    20,
    Math.floor((size.width - gutter - RIGHT_PADDING) / charWidth),
  );
  const layoutKey = `${wrap}/${columns}/${scope.logStart ?? ""}`;
  const estimates = useMemo(
    () => estimateBlocks(lines, columns, wrap),
    [lines, columns, wrap],
  );
  const [measured, setMeasured] = useState<{
    key: string;
    heights: Map<number, number>;
  }>();
  const [measurementRequest, remeasured] = useReducer(
    (count: number) => count + 1,
    0,
  );
  const appliedLayout = useRef(layoutKey);
  const appliedLog = useRef({ start: scope.logStart, lines: lines.length });
  const openAtEnd = useRef(scope.logStart !== undefined && scope.partial);
  const heights = useMemo(() => {
    if (measured?.key !== layoutKey) return estimates;
    const result = Float64Array.from(estimates);
    for (const [block, height] of measured.heights) result[block] = height;
    return result;
  }, [estimates, layoutKey, measured]);
  const tops = useMemo(() => blockTops(heights), [heights]);

  // Find: the query is kept when the field closes; matches show while it is open.
  const [finding, setFinding] = useState(startFinding);
  const [query, setQuery] = useState("");
  // Which match is current belongs to one set of matches; a new set starts at its first.
  const [cursor, setCursor] = useState<{
    of: readonly Match[] | null;
    index: number;
  }>({ of: null, index: 0 });
  const deferred = useDeferredValue(query);
  const found = useMemo(
    () =>
      finding
        ? findMatches(index, deferred)
        : { matches: [] as Match[], capped: false },
    [finding, index, deferred],
  );
  const { matches } = found;
  const active = matches.length
    ? cursor.of === matches
      ? cursor.index
      : 0
    : -1;
  const reveal = useRef<Match | null>(null);
  const keep = useRef<Match | null>(null);
  const searchedLogStart = useRef(scope.logStart);

  function step(direction: 1 | -1) {
    if (!matches.length) return;
    const next = (active + direction + matches.length) % matches.length;
    setCursor({ of: matches, index: next });
    showMatch(matches[next]!);
  }
  /** Where a line starts in the stage's scrolling content, by estimate until it is drawn. */
  const offsetOfLine = useCallback(
    (target: number) => {
      const block = Math.floor(target / BLOCK_LINES);
      let offset = origin + tops[block]!;
      for (let line = block * BLOCK_LINES; line < target; line++)
        offset += rowsOf(lines[line]!.length, columns, wrap) * LINE_HEIGHT;
      return offset;
    },
    [origin, tops, lines, columns, wrap],
  );
  const selectedLine = lineJump && lineJump.line - firstLine - dropped;
  const lastJump = useRef<typeof lineJump>(undefined);
  /** Scroll so the match is in view: by estimate now, then exactly once it is drawn. */
  function showMatch(match: Match) {
    reveal.current = match;
    const stage = scrollerRef.current;
    if (!stage) return;
    const offset = offsetOfLine(match.line);
    const height = size.height || 600;
    if (
      offset < stage.scrollTop + SCOPE_LINE ||
      offset > stage.scrollTop + height - BAR_CLEARANCE
    )
      stage.scrollTop = Math.max(0, offset - height / 2);
    // Unwrapped, the match can sit past either edge of a long line.
    if (!wrap) {
      const start = gutter + match.start * charWidth;
      const end = gutter + match.end * charWidth;
      if (start < stage.scrollLeft || end > stage.scrollLeft + size.width)
        stage.scrollLeft = Math.max(0, (start + end - size.width) / 2);
    }
    // Where the estimate needs no scroll nothing else draws again, and the drawn mark has
    // not been measured yet: draw once more so it is.
    remeasured();
  }
  // A new query scrolls to its first match.
  useEffect(() => {
    const prepended = searchedLogStart.current !== scope.logStart;
    searchedLogStart.current = scope.logStart;
    const first = found.matches[0];
    if (first && !prepended) showMatch(first);
    // Only a new set of matches moves the view.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [found, scope.logStart]);

  function openFind() {
    if (finding) {
      inputRef.current?.focus();
      inputRef.current?.select();
      return;
    }
    const selected = window.getSelection()?.toString() ?? "";
    if (selected && selected.length <= 200 && !/[\r\n]/.test(selected))
      setQuery(selected);
    setFinding(true);
  }
  useEffect(() => {
    if (!finding) return;
    inputRef.current?.focus();
    inputRef.current?.select();
  }, [finding]);
  function closeFind() {
    if (!finding) return false;
    // The current match stays selected, so it can be copied.
    keep.current = active >= 0 ? matches[active]! : null;
    setFinding(false);
    scrollerRef.current?.focus({ preventScroll: true });
    return true;
  }
  useImperativeHandle(dismissFind, () => closeFind);
  useLayoutEffect(() => {
    const match = keep.current;
    if (finding || !match) return;
    keep.current = null;
    const text = listRef.current?.querySelector(
      `[data-line="${match.line}"] .attachment-text-content`,
    )?.firstChild;
    if (!text) return;
    const range = document.createRange();
    range.setStart(text, match.start);
    range.setEnd(text, match.end);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  }, [finding]);

  const toggleWrap = useCallback(() => {
    layoutAnchor.current = viewAnchor(scrollerRef.current, listRef.current);
    setPreference("attachmentWrap", !wrap);
  }, [wrap, scrollerRef]);
  useEffect(() => {
    // The stage hands every key it hears to the format showing in it.
    keysRef.current = (event: KeyboardEvent) => {
      if (event.altKey || event.defaultPrevented) return;
      const inField =
        event.target instanceof HTMLElement &&
        event.target.closest("input, textarea, select, [contenteditable]");
      if (matchesShortcut(event, "attachments-find")) {
        if (inField && event.key === "/") return;
        event.preventDefault();
        openFind();
      } else if (finding && event.key === "Escape") {
        event.preventDefault();
        closeFind();
      } else if (
        !inField &&
        (event.metaKey || event.ctrlKey) &&
        !event.shiftKey &&
        event.key.toLowerCase() === "a"
      ) {
        // Select all means the whole log, not the page behind it; only the drawn rows exist.
        event.preventDefault();
        if (listRef.current)
          window.getSelection()?.selectAllChildren(listRef.current);
      } else if (inField || event.ctrlKey || event.metaKey) return;
      else if (matchesShortcut(event, "attachments-wrap")) {
        event.preventDefault();
        toggleWrap();
      }
    };
    return () => {
      keysRef.current = null;
    };
    // `openFind` reads the current find state.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [keysRef, toggleWrap, finding]);

  // The block range to draw: the view, and a screen of lines either side.
  const relative = Math.max(0, scrollTop - origin);
  const viewHeight = size.height || 600;
  const first = blockAt(tops, relative - viewHeight);
  const last = blockAt(tops, relative + 2 * viewHeight);
  const blocks = heights.length;

  // A new layout (Wrap lines, a resize) changes every line's height: the view keeps the line
  // it was on. A scroll to a match that is under way finds its own place instead.
  useLayoutEffect(() => {
    const stage = scrollerRef.current;
    if (!stage) return;
    const resized = appliedLayout.current !== layoutKey;
    appliedLayout.current = layoutKey;
    const previous = appliedLog.current;
    appliedLog.current = { start: scope.logStart, lines: lines.length };
    const prepended =
      scope.logStart !== undefined && previous.start !== scope.logStart;
    if (prepended) reveal.current = null;
    // The first width measurement replaces the initial wrap estimate. A link
    // takes precedence over restoring the top line of that provisional layout.
    if (openAtEnd.current && !lineJump) {
      if (!size.width || !size.height) return;
      openAtEnd.current = false;
      stage.scrollTop = Math.max(0, stage.scrollHeight - stage.clientHeight);
    } else if (
      lineJump &&
      lastJump.current !== lineJump &&
      selectedLine !== undefined &&
      selectedLine >= 0 &&
      selectedLine < lines.length
    ) {
      if (!size.width) return;
      lastJump.current = lineJump;
      stage.scrollTop = Math.max(
        0,
        offsetOfLine(selectedLine) - stage.clientHeight / 2,
      );
    } else {
      const anchor = layoutAnchor.current;
      if (!resized || !anchor || reveal.current) return;
      const added = prepended ? lines.length - previous.lines : 0;
      stage.scrollTop = Math.max(
        0,
        offsetOfLine(anchor.line + added) - anchor.offset,
      );
    }
    setScrollTop(stage.scrollTop);
  }, [
    layoutKey,
    offsetOfLine,
    scrollerRef,
    lineJump,
    selectedLine,
    lines.length,
    scope.logStart,
    size.height,
    size.width,
  ]);

  // After drawing: take the real height of each block, keeping the view still, and
  // finish a scroll to a match.
  useLayoutEffect(() => {
    const list = listRef.current;
    const stage = scrollerRef.current;
    if (!list || !stage) return;
    const anchor = blockAt(tops, relative);
    let shift = 0;
    let updatedHeights: Map<number, number> | undefined;
    for (const element of list.querySelectorAll<HTMLElement>("[data-block]")) {
      const block = Number(element.dataset["block"]);
      const height = element.offsetHeight;
      if (height === 0 || Math.abs(height - heights[block]!) < 1) continue;
      updatedHeights ??= new Map(
        measured?.key === layoutKey ? measured.heights : undefined,
      );
      updatedHeights.set(block, height);
      if (block < anchor) shift += height - heights[block]!;
    }
    if (updatedHeights) {
      const heights = updatedHeights;
      const frame = requestAnimationFrame(() => {
        if (shift) stage.scrollTop += shift;
        setMeasured({ key: layoutKey, heights });
      });
      return () => cancelAnimationFrame(frame);
    }
    const target = reveal.current
      ? list.querySelector<HTMLElement>("[data-current]")
      : null;
    if (target) {
      reveal.current = null;
      const stageBox = stage.getBoundingClientRect();
      const box = target.getBoundingClientRect();
      const top = box.top - stageBox.top;
      if (top < SCOPE_LINE + 8 || top > stageBox.height - BAR_CLEARANCE)
        stage.scrollTop += top - stageBox.height / 2;
      // Tabs and wide characters draw wider than the estimate of where an unwrapped match
      // sits, so the drawn mark is what decides whether it needs to come into view.
      if (!wrap) {
        const left = box.left - stageBox.left;
        const right = box.right - stageBox.left;
        if (left < 0 || right > stageBox.width)
          stage.scrollLeft += (left + right - stageBox.width) / 2;
      }
    }
    layoutAnchor.current = viewAnchor(stage, list);
  }, [
    heights,
    layoutKey,
    measured,
    measurementRequest,
    relative,
    scrollerRef,
    size,
    tops,
    wrap,
  ]);

  // Dragging a long way draws other lines and drops the rows the drag began on. The
  // browser then moves that edge of the selection onto the list itself, so the last
  // line it was seen in is kept until the selection is cleared or starts elsewhere.
  const edges = useRef<{ anchor: Position | null; focus: Position | null }>({
    anchor: null,
    focus: null,
  });
  useEffect(() => {
    function track() {
      const list = listRef.current;
      const selection = window.getSelection();
      const { anchorNode, focusNode } = selection ?? {};
      if (
        !list ||
        !selection ||
        selection.isCollapsed ||
        !anchorNode ||
        !focusNode ||
        !list.contains(anchorNode) ||
        !list.contains(focusNode)
      ) {
        edges.current = { anchor: null, focus: null };
        return;
      }
      const anchor = positionOf(
        list,
        lines,
        anchorNode,
        selection.anchorOffset,
      );
      const focus = positionOf(list, lines, focusNode, selection.focusOffset);
      if (!anchor && !focus) return;
      edges.current = {
        anchor: anchor ?? edges.current.anchor,
        focus: focus ?? edges.current.focus,
      };
    }
    document.addEventListener("selectionchange", track);
    return () => document.removeEventListener("selectionchange", track);
  }, [lines]);

  function onCopy(event: ClipboardEvent) {
    const list = listRef.current;
    const selection = window.getSelection();
    if (
      !list ||
      !selection ||
      selection.isCollapsed ||
      !selection.anchorNode ||
      !selection.focusNode
    )
      return;
    // Select all: the list itself is both ends, and every line is meant, drawn or not.
    if (selection.anchorNode === list && selection.focusNode === list) {
      event.clipboardData.setData("text/plain", lines.join("\n"));
      event.preventDefault();
      return;
    }
    const anchor =
      positionOf(list, lines, selection.anchorNode, selection.anchorOffset) ??
      edges.current.anchor;
    const focus =
      positionOf(list, lines, selection.focusNode, selection.focusOffset) ??
      edges.current.focus;
    // Lines scrolled out of the drawn range still copy; the line numbers never do.
    if (!anchor || !focus) return;
    const forward =
      anchor.line < focus.line ||
      (anchor.line === focus.line && anchor.column <= focus.column);
    event.clipboardData.setData(
      "text/plain",
      forward
        ? selectionText(lines, anchor, focus)
        : selectionText(lines, focus, anchor),
    );
    event.preventDefault();
  }

  const currentBlock =
    active >= 0 ? Math.floor(matches[active]!.line / BLOCK_LINES) : -1;
  const drawn: ReactNode[] = [];
  for (let block = first; block <= Math.min(last, blocks - 1); block++)
    drawn.push(
      <Block
        key={block}
        block={block}
        lines={lines}
        offset={firstLine + dropped - 1}
        matches={matches}
        current={block === currentBlock ? active : -1}
        selectedLine={selectedLine}
        editedLines={editedLines}
        lineActions={lineActions}
        language={language}
      />,
    );
  const above = blocks ? tops[first]! : 0;
  const below = blocks
    ? tops[blocks]! - tops[Math.min(last, blocks - 1) + 1]!
    : 0;

  return (
    <>
      {note && (
        <div
          className="attachment-text-scope"
          style={
            size.width
              ? ({ "--stage-width": `${size.width}px` } as CSSProperties)
              : undefined
          }
        >
          <DesktopIcon name="Info" />
          {note}
          {showEarlier}
        </div>
      )}
      <div
        ref={listRef}
        role="document"
        aria-label={`Text of ${name}`}
        className="attachment-text"
        data-wrap={wrap ? "" : undefined}
        style={
          {
            "--text-hang": `${HANG}ch`,
            "--text-gutter": `${gutter}px`,
          } as CSSProperties
        }
        tabIndex={reachable ? 0 : undefined}
        onCopy={onCopy}
      >
        <span
          ref={probeRef}
          className="attachment-text-probe"
          aria-hidden="true"
        >
          {"0".repeat(PROBE_CHARS)}
        </span>
        <div style={{ height: above }} aria-hidden="true" />
        {drawn}
        <div style={{ height: below + BAR_CLEARANCE }} aria-hidden="true" />
      </div>
      <ViewBarFind
        stageWidth={size.width}
        finding={finding}
        wrap={wrap}
        query={query}
        onQuery={setQuery}
        count={matches.length}
        capped={found.capped}
        active={active}
        inputRef={inputRef}
        onOpen={openFind}
        onClose={closeFind}
        onStep={step}
        onWrap={toggleWrap}
        views={views}
      />
    </>
  );
}

/** The line above the text when it is not the whole file, in the fewest words. */
function scopeNote(scope: Scope, shown: number, dropped: number) {
  const rest = "Open it in its app for the rest.";
  if (dropped > 0)
    return `Showing the last ${shown.toLocaleString()} lines of ${formatSize(scope.total_bytes)}. ${rest}`;
  if (scope.partial && scope.logStart !== undefined)
    return `Showing the last ${formatSize(scope.shown_bytes)} of ${formatSize(scope.total_bytes)}. Line numbers start at the first loaded line.`;
  if (scope.partial)
    return `Showing the last ${formatSize(scope.shown_bytes)} of ${formatSize(scope.total_bytes)}. ${rest}`;
  return null;
}

function ViewBarFind({
  stageWidth,
  finding,
  wrap,
  query,
  onQuery,
  count,
  capped,
  active,
  inputRef,
  onOpen,
  onClose,
  onStep,
  onWrap,
  views,
}: {
  stageWidth: number;
  finding: boolean;
  wrap: boolean;
  query: string;
  onQuery: (value: string) => void;
  count: number;
  capped: boolean;
  active: number;
  inputRef: RefObject<HTMLInputElement | null>;
  onOpen: () => void;
  onClose: () => void;
  onStep: (direction: 1 | -1) => void;
  onWrap: () => void;
  views?: ReactNode;
}) {
  const status = !query
    ? ""
    : count === 0
      ? "No matches"
      : `${(active + 1).toLocaleString()} of ${count.toLocaleString()}${capped ? "+" : ""}`;
  return (
    <ViewBar label="View" stageWidth={stageWidth}>
      <ViewBarGroup label="Find">
        {finding ? (
          <>
            <span className="view-bar-search">
              <DesktopIcon name="Search" size={14} />
              <Input
                ref={inputRef}
                variant="inline"
                className="h-6 w-44"
                aria-label="Find in the text"
                placeholder="Find"
                autoComplete="off"
                spellCheck={false}
                data-view-field=""
                value={query}
                onChange={(event) => onQuery(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") {
                    event.preventDefault();
                    onStep(event.shiftKey ? -1 : 1);
                  } else if (event.key === "Escape") {
                    event.preventDefault();
                    onClose();
                  }
                }}
              />
            </span>
            <span
              className="view-bar-of attachment-text-count"
              role="status"
              aria-live="polite"
            >
              {status}
            </span>
            <IconButton
              label="Previous match"
              disabled={count === 0}
              onClick={() => onStep(-1)}
            >
              <DesktopIcon name="ChevronUp" />
            </IconButton>
            <IconButton
              label="Next match"
              disabled={count === 0}
              onClick={() => onStep(1)}
            >
              <DesktopIcon name="ChevronDown" />
            </IconButton>
            <IconButton label="Close find" onClick={onClose}>
              <DesktopIcon name="X" />
            </IconButton>
          </>
        ) : (
          <Button
            variant="ghost"
            size="compact"
            aria-keyshortcuts="Meta+F /"
            onClick={onOpen}
          >
            <DesktopIcon name="Search" />
            Find
          </Button>
        )}
      </ViewBarGroup>
      <ViewBarGroup>
        <Button
          variant="ghost"
          size="compact"
          aria-pressed={wrap}
          aria-keyshortcuts="W"
          onClick={onWrap}
        >
          <TextWrap aria-hidden="true" />
          Wrap lines
        </Button>
      </ViewBarGroup>
      {views}
    </ViewBar>
  );
}

/** A group of lines, drawn again only when its lines or its matches change. */
const Block = memo(function Block({
  block,
  lines,
  offset,
  matches,
  current,
  selectedLine,
  editedLines,
  lineActions,
  language,
}: {
  block: number;
  lines: readonly string[];
  /** The file's line number of the first line, less one. */
  offset: number;
  matches: readonly Match[];
  /** The index of the current match when it is in this block, else -1. */
  current: number;
  selectedLine: number | undefined;
  editedLines: ReadonlySet<number> | undefined;
  lineActions: TextLineActions | undefined;
  language: string | undefined;
}) {
  const from = block * BLOCK_LINES;
  const to = Math.min(from + BLOCK_LINES, lines.length);
  const rows: ReactNode[] = [];
  // shortcut: tokens are colored per line, revisit when multiline tokens need exact colors.
  const highlighter = useSyntaxHighlighting(Boolean(language));
  let next = matches.length ? firstMatchFrom(matches, from) : 0;
  for (let line = from; line < to; line++) {
    const number = offset + line + 1;
    const text = lines[line]!;
    const editor = lineActions?.editor(number, text);
    const start = next;
    while (next < matches.length && matches[next]!.line === line) next++;
    rows.push(
      <div
        key={line}
        className={
          selectedLine === line
            ? "attachment-text-line bg-accent"
            : "attachment-text-line"
        }
        aria-current={selectedLine === line ? "location" : undefined}
        data-line={line}
        data-n={number}
        data-chat-edit={editedLines?.has(number) || undefined}
      >
        {lineActions?.action(number, text)}
        <span className="attachment-text-content">
          {start === next
            ? highlightedCode(highlighter, language ?? "", lines[line]!)
            : marked(lines[line]!, matches, start, next, current)}
        </span>
        {editor && <div className="attachment-text-line-editor">{editor}</div>}
      </div>,
    );
  }
  return <div data-block={block}>{rows}</div>;
});

/** A line with its matches (`matches[start..end]`) set apart; the current one is marked. */
function marked(
  text: string,
  matches: readonly Match[],
  start: number,
  end: number,
  current: number,
) {
  const parts: ReactNode[] = [];
  let at = 0;
  for (let index = start; index < end; index++) {
    const match = matches[index]!;
    if (match.start > at) parts.push(text.slice(at, match.start));
    parts.push(
      <mark
        key={index}
        className="attachment-text-match"
        data-current={index === current ? "" : undefined}
      >
        {text.slice(match.start, match.end)}
      </mark>,
    );
    at = match.end;
  }
  if (at < text.length) parts.push(text.slice(at));
  return parts;
}

/** The first line in view and how far its top is from the stage's, or null when none is drawn. */
function viewAnchor(stage: HTMLElement | null, list: HTMLElement | null) {
  if (!stage || !list) return null;
  const top = stage.getBoundingClientRect().top;
  for (const row of list.querySelectorAll<HTMLElement>("[data-line]")) {
    const box = row.getBoundingClientRect();
    if (box.bottom > top)
      return { line: Number(row.dataset["line"]), offset: box.top - top };
  }
  return null;
}

/** The line and character a selection edge sits at, or null when it is not in a line. */
function positionOf(
  list: HTMLElement,
  lines: readonly string[],
  node: Node,
  offset: number,
): Position | null {
  const element = node instanceof Element ? node : node.parentElement;
  const row = element?.closest<HTMLElement>("[data-line]");
  if (!row || !list.contains(row)) return null;
  const line = Number(row.dataset["line"]);
  const content = row.querySelector(".attachment-text-content");
  if (!content) return null;
  if (!content.contains(node))
    return { line, column: offset > 0 ? (lines[line]?.length ?? 0) : 0 };
  const range = document.createRange();
  range.setStart(content, 0);
  range.setEnd(node, offset);
  return { line, column: range.toString().length };
}
