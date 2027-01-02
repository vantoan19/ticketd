/**
 * One open Design: every screen on one canvas, the path to the screen you are at,
 * Play, and the comments on this version.
 */
import {
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { closeBackLayer, LAYER, useBackLayer } from "@/lib/back-layers";
import type { DesignLastPlace } from "../../last-place";
import {
  PreviewDiscussionContext,
  type PlaceMarks,
} from "../../preview-discussion";
import { commentsOn, designPlace } from "../design-comments";
import {
  destinationsOf,
  flowFor,
  matchDestination,
  playReducer,
  stepsOf,
  type FrameState,
} from "../design-model";
import type { DesignTextEdit, DesignValueEdit } from "@/lib/api/design-hand";
import { useHandCanvas, type HandBoard } from "../hand/use-hand-canvas";
import { useElementSize } from "../use-design";
import { arrange, type PlacedScreen } from "./arrange";
import { ArrowLayer } from "./ArrowLayer";
import { PANEL_ROOM, visible, type Middle } from "./camera";
import {
  CanvasContext,
  type CanvasActions,
  type CanvasSlots,
  type PictureReport,
} from "./canvas-context";
import { CanvasSurface } from "./CanvasSurface";
import { LeftOut } from "./LeftOut";
import { MissingParts } from "./Missing";
import { PageMenu } from "./PageMenu";
import { BesideChatContext } from "../comments/beside";
import { CommentsContext } from "../comments/context";
import { CanvasNotice } from "./floats";
import { CanvasHeaderContext } from "./header";
import { TimeLineContext } from "../versions/context";
import { PlayButton } from "./PlayButton";
import { PlayStage } from "./PlayStage";
import {
  ScreenMenu,
  ScreenSearch,
  SEARCHED,
  type ListSection,
} from "./ScreenList";
import type { ScreenData } from "./ScreenNode";
import { PicturePaneContext } from "./picture-pane";
import { useCamera } from "./use-camera";
import { useCanvasKeys } from "./use-canvas-keys";
import type {
  PictureSource,
  ScreenPicture,
  ScreenSource,
} from "./use-screen-picture";
import { useUnfinishedPlay, type Unfinished } from "../work/use-unfinished";
import "./canvas.css";

/** Narrower than this on the glass, a screen's number would run into the next. */
const NUMBERED = 18;
/** Pictures come in these widths, so zooming does not ask for new ones all the time. */
const WIDTHS = [200, 400, 800] as const;
/** No more pages run in the overview, whoever wrote them. */
const MOST_LIVE = 4;
/** Missing pictures are worth a word only after this long. */
const SLOW_MS = 1_500;
/** A screen you only pass over does not start its page. */
const SETTLE_MS = 120;
const NO_TEXTS: readonly DesignTextEdit[] = [];
const NO_VALUES: readonly DesignValueEdit[] = [];
/** Below this width the search panel would cover the canvas. */
const ROOMY = 780;

const allReady = (): FrameState => "ready";

export type DesignBoardProps = {
  design: ArtifactDesign;
  /** The saved version the list is of; the canvas keeps its place when it changes. */
  version?: string | undefined;
  /** An earlier version: it is looked at, not commented on. */
  old?: boolean | undefined;
  /** Absent while no screen has arrived to preview. */
  session: HtmlPreviewSession | null;
  /** The saved version the pictures are of; null for work that is none. */
  pictures: PictureSource | null;
  /** What stands for a screen that `pictures` does not show. */
  pictureOf?: ((id: string) => ScreenPicture) | undefined;
  frameStateOf?: ((id: string) => FrameState) | undefined;
  /** Names the contents a live page draws; it stays loaded while this holds. */
  frameKeyOf?: ((id: string) => string) | undefined;
  incomplete: boolean;
  /** The version is still the ZIP it came in. */
  zip?: boolean | undefined;
  /** Why Play is off, when the reason is not a missing File. */
  playHint?: string | undefined;
  /** What is said about this version, over the canvas. */
  strip?: ReactNode;
  /** A panel stands over the canvas at the right, so screens keep out from under it. */
  reserve?: boolean | undefined;
  /** The screen to open at; absent to see everything. */
  screen?: string | undefined;
  flow?: string | undefined;
  /** The screen the person is at now. */
  onScreen?: ((id: string) => void) | undefined;
  /** The page to open at; absent for the first. */
  page?: string | undefined;
  /** The page the person is at, in a Design with several. */
  onPage?: ((id: string) => void) | undefined;
  /** Where the person was, when no screen is named. */
  resume?:
    | (Pick<DesignLastPlace, "screen" | "page"> & { view?: Middle | undefined })
    | undefined;
  /** Told the destination, then the position once the camera rests. */
  onStay?:
    | ((place: Pick<DesignLastPlace, "screen" | "page" | "view">) => void)
    | undefined;
  /** Comments on this version; absent where none are read. */
  marks?: PlaceMarks | undefined;
  slots?: CanvasSlots | undefined;
  /** Screens an Agent has written since this version, drawn live over it. */
  handed?: Unfinished | undefined;
  /** Arranging by hand; absent where nothing may be arranged. */
  hand?: HandBoard | undefined;
};

const NO_SLOTS: CanvasSlots = {};

function byFile<T extends { file: string }>(edits: readonly T[]) {
  const files = new Map<string, T[]>();
  for (const edit of edits)
    files.set(edit.file, [...(files.get(edit.file) ?? []), edit]);
  return files;
}

function useSettled<T>(value: T) {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), SETTLE_MS);
    return () => clearTimeout(timer);
  }, [value]);
  return settled;
}

export function DesignBoard({
  design,
  version,
  old = false,
  session,
  pictures,
  pictureOf,
  frameStateOf = allReady,
  frameKeyOf,
  incomplete,
  zip = false,
  playHint,
  strip,
  reserve,
  screen,
  flow,
  onScreen,
  page: entryPage,
  onPage,
  resume,
  onStay,
  marks: allMarks,
  slots: allSlots = NO_SLOTS,
  hand: allHand,
  handed,
}: DesignBoardProps) {
  // Beside the list it is only a picture: no tools, and nothing to do but open it.
  const picture = useContext(PicturePaneContext);
  const marks = picture ? undefined : allMarks;
  const slots = picture ? NO_SLOTS : allSlots;
  const hand = picture ? undefined : allHand;
  const destinations = useMemo(() => destinationsOf(design), [design]);
  const pages = useMemo(
    () => (design.pages.length ? design.pages.map(({ id }) => id) : [""]),
    [design],
  );
  const laidPages = useMemo(
    () => new Map(pages.map((id) => [id, arrange(design, id)])),
    [design, pages],
  );
  const [root, setRoot] = useState<HTMLDivElement | null>(null);
  const measured = useElementSize(root);
  const besideChat = !!useContext(BesideChatContext);
  const discussion = useContext(PreviewDiscussionContext);
  const talking = !!discussion?.fieldPlace && !discussion.coversCanvas;
  const size = useMemo(
    () => ({ ...measured, besideChat, talking }),
    [measured, besideChat, talking],
  );
  const linked = screen && destinations.has(screen) ? screen : null;
  const [left] = useState(() => (screen || picture ? undefined : resume));
  // A list of one screen has nothing to choose from, so you stand at it.
  const only =
    !picture && destinations.size === 1 ? [...destinations.keys()][0]! : null;
  const start =
    linked ??
    (left?.screen && destinations.has(left.screen) ? left.screen : only);
  // The page shown, and the screen to stand at when it comes.
  const [shownAt, setShownAt] = useState(() => ({
    page:
      (start && destinations.get(start)!.page) ??
      pages.find((id) => id === (entryPage ?? left?.page)) ??
      pages[0]!,
    target: start,
  }));

  // Reading order through all pages: what the numbers, Play and the list follow.
  const reading = useMemo(
    () =>
      pages.flatMap((id) =>
        laidPages.get(id)!.sections.flatMap(({ ids }) => ids),
      ),
    [pages, laidPages],
  );
  const reducer = useMemo(
    () => playReducer(design, reading),
    [design, reading],
  );
  const [play, dispatch] = useReducer(reducer, null);
  // A flow may lead to another page, which then is the one shown.
  const playedPage = play && destinations.get(play.id)?.page;
  // Another version may not have the page that was shown.
  const page =
    playedPage ?? (laidPages.has(shownAt.page) ? shownAt.page : pages[0]!);
  const laid = laidPages.get(page)!;
  const large = destinations.size > SEARCHED;
  const [searching, setSearching] = useState<boolean | null>(null);
  // Said once per opening; closing it leaves the rest of the notices.
  const [leftOut, setLeftOut] = useState(design.omitted.length > 0 && !picture);
  const [entries, setEntries] = useState(false);
  // An imported canvas's missing files are said once the entries are.
  const [missingSaid, setMissingSaid] = useState(!design.missing?.length);
  const lacking = !leftOut && !missingSaid && !!design.missing?.length;
  const [warning, setWarning] = useState<{
    words: string;
    closed: boolean;
  } | null>(null);
  const warn = useCallback(
    (words: string) =>
      setWarning((now) =>
        now?.words === words ? now : { words, closed: false },
      ),
    [setWarning],
  );
  const warned = !!warning && !warning.closed;
  /** What the camera frames the Design in: a notice takes the top of it. */
  const framed = useMemo(
    () => ({ ...size, noticed: leftOut || lacking || warned }),
    [size, leftOut, lacking, warned],
  );
  const missing = useMemo(
    () => new Map(design.missing?.map((each) => [each.screen, each])),
    [design],
  );
  // Which pictures have arrived, for the notice about those that have not.
  const [arrived, setArrived] = useState<Record<string, PictureReport>>({});
  // What was said about one version is not carried to the next.
  const [seen, setSeen] = useState(version);
  if (seen !== version) {
    setSeen(version);
    setLeftOut(design.omitted.length > 0);
    setEntries(false);
    setArrived({});
    setMissingSaid(!design.missing?.length);
    dispatch({ type: "stop" });
  }
  const entriesOpen = (leftOut || lacking) && entries && !play;
  // A large Design opens with its search where there is room for both.
  const panel =
    !picture &&
    (searching ?? (large && size.width >= ROOMY && !shownAt.target && !left));
  const camera = useCamera(
    laid.screens,
    laid.titles,
    framed,
    shownAt.target,
    // The entries of what was left out take the search's place and its room.
    panel || entriesOpen || reserve ? PANEL_ROOM : 0,
    laid.notes,
    page,
    version,
    // The place is for the page it is on.
    {
      resume: page === shownAt.page && !playedPage ? left?.view : undefined,
      still: !!picture,
    },
  );
  const { here } = camera;
  const texts = useMemo(() => byFile(hand?.texts ?? []), [hand?.texts]);
  const values = useMemo(() => byFile(hand?.values ?? []), [hand?.values]);
  const arranging = useHandCanvas({
    hand,
    design,
    page,
    laid,
    camera,
    root,
  });
  // Remember the destination immediately. A review can replace this board
  // before the camera comes to rest and reports its final position.
  const stay = useRef(() => {});
  useEffect(() => {
    stay.current = () => {
      if (picture) return;
      onStay?.({
        page: pages.length > 1 ? page : undefined,
        screen: camera.here ?? undefined,
        view: camera.place(),
      });
    };
  });
  // A move within one screen need not change "here". Flush the destination
  // before a proposed board replaces this one, even inside the rest delay.
  useLayoutEffect(() => () => stay.current(), []);
  const restAt = camera.rest;
  // Also as another version arrives, so that the place names what is shown.
  useEffect(() => {
    if (restAt) stay.current();
  }, [restAt, here, page, version]);
  // At one screen it would lie over the one beside it. The entries of what was
  // left out stand in the same place, so only one of the two is open.
  const searchOpen = !entriesOpen && (searching ?? (panel && !here));
  const stop = () => {
    if (playedPage != null)
      setShownAt((now) =>
        now.page === playedPage ? now : { page: playedPage, target: null },
      );
    dispatch({ type: "stop" });
  };
  // At a screen, the search that opened by itself is gone: only a panel that
  // stays takes room.
  const stays = searching || entriesOpen || reserve ? PANEL_ROOM : 0;
  const openAnywhere = (id: string, room = stays) => {
    const on = destinations.get(id)?.page;
    if (on === undefined) return;
    if (on === page) camera.openScreen(id, true, room);
    else setShownAt({ page: on, target: id });
  };
  // You leave Play at the screen you reached.
  const leavePlay = () => {
    const reached = play?.id;
    stop();
    if (reached) openAnywhere(reached);
  };
  const toPage = (id: string) => {
    stop();
    setShownAt({ page: id, target: null });
  };
  const reportPage = useRef(onPage);
  useEffect(() => {
    reportPage.current = onPage;
  });
  useEffect(() => {
    if (pages.length > 1) reportPage.current?.(page);
  }, [page, pages]);

  // At one screen a press picks the part under it and presses nothing on the page.
  const picking = !!marks && !play && marks.relocating;
  // An earlier version takes no words.
  const takesComments = !!marks && (!old || marks.relocating);
  const commenting = takesComments && !play && (picking || !!here);
  const cancel = useRef(marks?.cancel);
  useEffect(() => {
    cancel.current = marks?.cancel;
  });
  const leaveComment = useCallback(() => {
    cancel.current?.();
  }, []);
  const startPlay = (from: string | null, chosen?: string) => {
    leaveComment();
    // The flow a comment was read in stays the one, while it has this screen.
    const read = design.flows.find(
      (each) => each.id === flow && !!from && each.steps.includes(from),
    );
    dispatch({ type: "play", from, flow: chosen ?? read?.id ?? null });
  };

  const closeSearch = () => setSearching(false);

  const at = play?.id ?? here;
  const report = useRef(onScreen);
  useEffect(() => {
    report.current = onScreen;
  });
  useEffect(() => {
    if (at) report.current?.(at);
  }, [at]);

  useBackLayer(!!here && !picture, camera.allScreens);
  useBackLayer(!!play, leavePlay);
  useBackLayer(picking, leaveComment);

  // New for each version: a picture that stays up is then reported anew.
  const reportPicture = useCallback(
    (id: string, picture: PictureReport) => {
      void version;
      setArrived((now) =>
        // A picture let go off screen has still arrived once.
        now[id] === picture ||
        (picture === "none" && (now[id] === "ready" || !(id in now)))
          ? now
          : { ...now, [id]: picture },
      );
    },
    [version],
  );
  // Said once, until closed.
  const unpictured = Object.values(arrived).includes("unsupported");

  // Screens that arrived while you look: all stay in view if all were, and each
  // carries a dot until you open it.
  const known = useRef<Set<string> | null>(null);
  const [unseen, setUnseen] = useState<ReadonlySet<string>>(new Set());
  useEffect(() => {
    const before = known.current;
    known.current = new Set(destinations.keys());
    if (!before || pictures?.stored) return;
    const added = [...destinations.keys()].filter((id) => !before.has(id));
    if (!added.length) return;
    setUnseen((now) => new Set([...now, ...added]));
    // Asked of the camera now: a click just made is not drawn yet.
    if (!camera.canShowAll()) camera.fit();
  }, [destinations, pictures?.stored, camera]);
  if (here && unseen.has(here))
    setUnseen(new Set([...unseen].filter((id) => id !== here)));
  const rest = camera.rest;
  const liveHere = useSettled(here);
  const near = rest ? visible(rest, laid.screens, size, 0.5) : null;
  const kept = rest ? visible(rest, laid.screens, size, 1) : null;
  const shown = rest ? visible(rest, laid.screens, size, 0) : null;
  const ready = (id: string) => frameStateOf(id) === "ready";
  // A screen is drawn again when its data changes, so the same source is the
  // same object each time.
  const [sources] = useState(() => new Map<string, ScreenSource>());
  const one = (source: ScreenSource | null) => {
    if (!source) return null;
    const name = JSON.stringify(source);
    const held = sources.get(name) ?? source;
    sources.set(name, held);
    return held;
  };
  /** What stands for a screen, and whether its page runs when it is near. */
  const standsFor = (id: string): ScreenPicture & { state: FrameState } => {
    // What an Agent wrote and has not saved is drawn from what it handed over.
    const made = handed?.stateOf(id);
    if (made) return { source: handed!.draftOf(id), runs: true, state: made };
    const state = frameStateOf(id);
    const own = pictureOf?.(id) ?? { source: pictures, runs: !pictures };
    return {
      ...own,
      // Only a draft is drawn before its page can be.
      source:
        state === "ready" || (own.source && "attemptId" in own.source)
          ? own.source
          : null,
      state,
    };
  };
  const live = new Set<string>(
    liveHere && standsFor(liveHere).state === "ready" ? [liveHere] : [],
  );
  if (rest) {
    const x = (size.width / 2 - rest.x) / rest.z;
    const y = (size.height / 2 - rest.y) / rest.z;
    const away = (each: PlacedScreen) =>
      Math.hypot(each.x + each.width / 2 - x, each.y + each.height / 2 - y);
    const candidates = laid.screens
      .filter((each) => {
        if (!shown!.has(each.id)) return false;
        const { state, runs } = standsFor(each.id);
        return state === "ready" && (runs || unpictured);
      })
      .sort((a, b) => away(a) - away(b));
    for (const each of candidates) {
      if (live.size >= MOST_LIVE) break;
      live.add(each.id);
    }
  }
  /** Until its own is drawn, a changed screen shows the saved one's picture. */
  const earlier = pictures ? { ...pictures, stored: true } : null;

  const widthOf = (id: string, width: number) => {
    if (!rest || !kept!.has(id)) return null;
    if (!near!.has(id)) return WIDTHS[0];
    const needed = width * rest.z * (window.devicePixelRatio || 1);
    return WIDTHS.find((each) => each >= needed) ?? WIDTHS[2];
  };
  const goAll = () => {
    stop();
    if (here) camera.allScreens();
    else camera.fit();
  };
  const header = useContext(CanvasHeaderContext);
  const timeLine = useContext(TimeLineContext);
  useEffect(() => {
    if (picking && !old && timeLine?.open) timeLine.close();
  }, [picking, old, timeLine]);
  const comments = useContext(CommentsContext);
  const all = useRef(goAll);
  useLayoutEffect(() => {
    all.current = goAll;
  });
  const bindAll = header?.bindAll;
  useEffect(() => {
    bindAll?.(() => all.current());
    return () => bindAll?.(null);
  }, [bindAll]);

  const keys = useCanvasKeys({
    root,
    path: header?.path ?? root,
    screens: laid.screens,
    reading: laid.sections.flatMap(({ ids }) => ids),
    here,
    play: !!play,
    step: (forward) => dispatch({ type: forward ? "next" : "back" }),
    dismiss: () => {
      // The innermost first, one for each press.
      if (picking) leaveComment();
      else if (play) leavePlay();
      else if (comments?.open) comments.close();
      else if (comments?.listing) comments.unlist();
      else if (entriesOpen) setEntries(false);
      else if (searchOpen) {
        closeSearch();
        header?.path?.querySelector<HTMLElement>("[data-path-list]")?.focus();
      } else if (timeLine?.open) timeLine.close();
      else return false;
      return true;
    },
    back: () => {
      if (!camera.canShowAll()) return false;
      goAll();
      return true;
    },
    open: (id) => open(id),
    reveal: camera.reveal,
    fit: camera.fit,
    zoomBy: camera.zoomBy,
  });
  const order = new Map(reading.map((id, index) => [id, index]));
  const numberOf = (id: string) => String(order.get(id)! + 1).padStart(3, "0");
  const dataOf = (id: string): ScreenData => {
    const item = destinations.get(id)!;
    const made = handed?.stateOf(id);
    const shown = standsFor(id);
    const { source, state } = shown;
    return {
      item,
      tab: id === keys.tabStop && !picture,
      here: id === here,
      number:
        large && item.screen.width * (rest?.z ?? 1) >= NUMBERED
          ? numberOf(id)
          : null,
      width: widthOf(id, item.screen.width),
      live: live.has(id),
      source: one(source),
      earlier: one(made ? earlier : (shown.earlier ?? null)),
      handed: !!made,
      unseen: unseen.has(id),
      liveKey: made
        ? handed!.keyOf(id)
        : (frameKeyOf?.(id) ?? session?.token ?? ""),
      session: made ? handed!.session : session,
      state,
      comments: commentsOn(marks?.pins, id),
      commenting,
      marks,
      texts: texts.get(item.location.file) ?? NO_TEXTS,
      values: values.get(item.location.file) ?? NO_VALUES,
    };
  };

  const open = openAnywhere;
  const playable = !incomplete && !!session;
  const actions: CanvasActions = {
    pictures,
    slots,
    report: reportPicture,
    warn,
    open: (id) => open(id),
    play: playable ? startPlay : undefined,
    move: arranging.move,
    comment: takesComments
      ? {
          start: (id) => open(id),
          pick: (destination, target) => {
            open(destination.id);
            marks.pick(
              designPlace(
                design,
                destination,
                flowFor(design, destination.id, flow ?? null),
                target,
              ),
            );
          },
          leave: () => {
            if (picking) leaveComment();
            else if (comments?.open) comments.close();
            else return closeBackLayer(LAYER.column);
            return true;
          },
        }
      : undefined,
  };
  // Screens read this through context, so it may only change when what it says does.
  const latest = useRef(actions);
  useLayoutEffect(() => {
    latest.current = actions;
  });
  const can = {
    play: playable,
    comment: takesComments,
    move: arranging.editable,
  };
  const ask = hand?.ask;
  const keep = hand?.keep;
  const writable = !!hand?.writable;
  const words = useMemo(
    () => (writable && ask && keep ? { ask, keep } : undefined),
    [writable, ask, keep],
  );
  const context = useMemo<CanvasActions>(
    () => ({
      pictures,
      slots,
      missing,
      report: reportPicture,
      warn,
      words,
      watch: camera.watch,
      open: (id) => latest.current.open(id),
      play: can.play ? (id) => latest.current.play?.(id) : undefined,
      move: can.move ? (id) => latest.current.move?.(id) : undefined,
      comment: can.comment
        ? {
            start: (id) => latest.current.comment?.start(id),
            pick: (d, target) => latest.current.comment?.pick(d, target),
            leave: () => !!latest.current.comment?.leave(),
          }
        : undefined,
    }),
    [
      pictures,
      slots,
      missing,
      reportPicture,
      warn,
      can.play,
      can.comment,
      can.move,
      words,
      camera.watch,
    ],
  );

  // By page, then section.
  const sections: ListSection[] = pages.flatMap((id) =>
    laidPages.get(id)!.sections.map((section) => ({
      title: [
        pages.length > 1 && design.pages.find((each) => each.id === id)?.title,
        section.title,
      ]
        .filter(Boolean)
        .join(" · "),
      screens: section.ids.map((id) => ({
        id,
        title: destinations.get(id)!.title,
        comments: commentsOn(marks?.pins, id),
        number: large ? numberOf(id) : undefined,
      })),
    })),
  );
  // Pictures that take long are counted, so an empty frame is not a mystery.
  // Only the screens in sight: far ones are not asked for. A screen an Agent
  // writes is drawn live, so no picture of it is on the way.
  const counted = laid.screens.filter(
    (each) =>
      shown?.has(each.id) &&
      ready(each.id) &&
      !handed?.stateOf(each.id) &&
      arrived[each.id] !== "unavailable",
  );
  const pictured = counted.filter(
    (each) => arrived[each.id] === "ready",
  ).length;
  // Walking past a version asks for no new picture, so none is waited for.
  const waiting =
    !!pictures && !pictures.stored && !unpictured && pictured < counted.length;
  const [slow, setSlow] = useState(false);
  const [quiet, setQuiet] = useState(false);
  useEffect(() => {
    if (!waiting) return;
    const timer = setTimeout(() => setSlow(true), SLOW_MS);
    return () => {
      clearTimeout(timer);
      setSlow(false);
    };
  }, [waiting]);

  // The keys work whenever nothing else holds them: at first, and after a
  // panel, the notice or Play took the focused control with it.
  const playingNow = !!play;
  useEffect(() => {
    if (document.activeElement === document.body)
      root?.focus({ preventScroll: true });
  }, [root, searchOpen, entriesOpen, leftOut, playingNow, quiet]);

  const name = (at && destinations.get(at)?.title) ?? "All screens";
  const trigger = (
    <Button
      variant="ghost"
      size="sm"
      data-path-list=""
      aria-label={`Screens: ${name}`}
      {...(large && {
        "aria-expanded": searchOpen,
        onClick: () => {
          setEntries(false);
          setSearching(!searchOpen);
        },
      })}
    >
      <span className="truncate">{name}</span>
      <DesktopIcon name="ChevronDown" size={12} />
    </Button>
  );
  const path = (
    <>
      <span aria-hidden="true" className="design-slash">
        /
      </span>
      {pages.length > 1 && (
        <PageMenu pages={design.pages} page={page} onPage={toPage} />
      )}
      {large ? (
        trigger
      ) : (
        <ScreenMenu
          trigger={trigger}
          sections={sections}
          here={at}
          pictures={pictures}
          onOpen={(id) => {
            stop();
            open(id);
          }}
          onAll={goAll}
        />
      )}
    </>
  );
  const closeOthers = () => {
    setSearching(false);
    setEntries(false);
  };
  const beforePlay = !play && slots.beforePlay?.(here, closeOthers);
  const playButton = (
    <PlayButton
      flows={design.flows}
      playing={!!play}
      disabled={!play && !playable}
      hint={incomplete ? playHint : undefined}
      onPlay={(chosen) => startPlay(here, chosen)}
      onStop={leavePlay}
    />
  );

  const playing = play && destinations.get(play.id);
  const playingPicture = playing && standsFor(playing.id);
  const playingWork = playing && handed?.stateOf(playing.id);
  const playedWorkSession = useUnfinishedPlay(play ? handed : undefined);
  const playSession =
    playingWork === "planned"
      ? null
      : (playedWorkSession ?? (playingWork ? null : session));
  return (
    <div
      ref={setRoot}
      className="design-viewer"
      // What an Ask names as selected.
      data-here={here ?? undefined}
      data-page={page}
      data-picture={picture ? "" : undefined}
      // WebKit gives a clicked button no focus: this holds it, so the keys work.
      tabIndex={-1}
      onKeyDownCapture={arranging.onKey}
      {...(!picture && keys.handlers)}
    >
      {header ? (
        <>
          {!picture && header.path && createPortal(path, header.path)}
          {!picture &&
            header.actions &&
            createPortal(
              <>
                {beforePlay}
                {playButton}
              </>,
              header.actions,
            )}
        </>
      ) : picture ? null : (
        <div className="design-own-head">
          {path}
          <span />
          {beforePlay}
          {playButton}
        </div>
      )}
      {strip}
      <div className="design-body">
        <CanvasContext.Provider value={context}>
          <div className="design-under" inert={!!play}>
            <CanvasSurface
              camera={camera}
              screens={laid.screens}
              titles={laid.titles}
              notes={laid.notes}
              dataOf={dataOf}
              onSpace={keys.space}
              hand={arranging.surface}
              onPicture={picture?.open}
              slots={{
                ...slots,
                between: [
                  (screens: PlacedScreen[]) => (
                    <ArrowLayer
                      flows={design.flows}
                      screens={screens}
                      zoom={rest?.z ?? 1}
                    />
                  ),
                  ...(slots.between ?? []),
                ],
                overRight: (
                  <>
                    {slots.overRight}
                    {!play &&
                      slots.overRightAt?.(here, searchOpen || entriesOpen)}
                    {searchOpen && (
                      <ScreenSearch
                        sections={sections}
                        onOpen={(id) => {
                          // The search closes, so it takes no room there.
                          open(id, reserve ? PANEL_ROOM : 0);
                          closeSearch();
                        }}
                        onClose={closeSearch}
                      />
                    )}
                  </>
                ),
              }}
            />
          </div>
        </CanvasContext.Provider>
        {play && playing && session && (
          <PlayStage
            session={playSession}
            picture={playingPicture?.source ?? null}
            earlier={
              playingWork ? (earlier ?? undefined) : playingPicture?.earlier
            }
            unfinished={!!playedWorkSession || !!playingWork || !!pictureOf}
            destination={playing}
            step={play.at}
            steps={stepsOf(design, play.flow, reading).length}
            command={play.command}
            onBack={() => dispatch({ type: "back" })}
            onNext={() => dispatch({ type: "next" })}
            onReached={(reached) => {
              // Screens may share an address: staying put is not a move.
              const { file, query, hash } = playing.location;
              const stayed =
                file === reached.path &&
                query === reached.query &&
                hash === reached.hash;
              const id = stayed
                ? play.id
                : matchDestination(destinations, reached);
              dispatch(id ? { type: "reached", id } : { type: "away" });
            }}
            onStop={leavePlay}
          />
        )}
        {leftOut && !play && (
          <LeftOut
            omitted={design.omitted}
            ready={destinations.size}
            shown={entries}
            onShown={(shown) => {
              if (shown) closeSearch();
              setEntries(shown);
            }}
            onClose={() => {
              setEntries(false);
              setLeftOut(false);
            }}
          />
        )}
        {lacking && !play && (
          <MissingParts
            missing={design.missing!}
            screens={
              new Map(design.screens.map(({ id, title }) => [id, title]))
            }
            zip={zip}
            shown={entries}
            onShown={(shown) => {
              if (shown) closeSearch();
              setEntries(shown);
            }}
            onClose={() => setMissingSaid(true)}
          />
        )}
        {warned && !leftOut && !lacking && !play && (
          <CanvasNotice
            sentence={warning.words}
            onClose={() => setWarning({ ...warning, closed: true })}
          />
        )}
        {!leftOut &&
          !reserve &&
          !lacking &&
          !warned &&
          !picture &&
          // A screen that is open keeps the room over it.
          !here &&
          slow &&
          waiting &&
          !quiet &&
          !play && (
            <CanvasNotice
              count
              sentence={`${pictured} of ${counted.length} pictures ready`}
              actions={
                shown!.size < laid.screens.length
                  ? [{ label: "Show all", run: () => camera.fit() }]
                  : []
              }
              onClose={() => setQuiet(true)}
            />
          )}
      </div>
      {arranging.menu}
      <span className="sr-only" aria-live="polite">
        {arranging.announced}
      </span>
      <span className="sr-only" role="status">
        {play ? `Playing: ${playing?.title}` : ""}
        {!play && here ? `${destinations.get(here)?.title} opened` : ""}
      </span>
    </div>
  );
}
