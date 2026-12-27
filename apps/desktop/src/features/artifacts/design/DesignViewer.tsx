import {
  useCallback,
  useEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
  useContext,
} from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { useBackLayer } from "@/lib/back-layers";
import {
  PreviewDiscussionContext,
  type PlaceMarks,
} from "../preview-discussion";
import { commentsOn, designPlace } from "./design-comments";
import { DesignCanvas } from "./DesignCanvas";
import { DesignOutline } from "./DesignOutline";
import { DesignToolbar } from "./DesignToolbar";
import {
  clampZoom,
  destinationsOf,
  initialSelection,
  matchDestination,
  previousStep,
  selectionReducer,
  ZOOM_STEP,
  type FrameState,
} from "./design-model";
import { useDesignPreview, useElementSize } from "./use-design";
import "./design.css";

/** Below this width the outline is a drawer over the canvas. */
const DRAWER_WIDTH = 780;

export type DesignViewerProps = {
  artifactId: string;
  versionId: string;
  /** The ordinary preview, shown for a version with no usable list of screens. */
  fallback?: ReactNode;
  /** Whether each destination's page is there yet; every one is by default. */
  frameStateOf?: ((id: string) => FrameState) | undefined;
  /** Start with the outline beside the canvas. */
  outline?: boolean;
  /** A File of this version is missing, so it cannot be played. */
  incomplete?: boolean;
  /** Why Play is off. */
  playHint?: string;
  /** The screen to open at; absent for the first. */
  screen?: string | undefined;
  /** The flow to open it in. */
  flow?: string | undefined;
  /** Open on that screen alone. */
  opened?: boolean | undefined;
  /** The File the screens are in, where comments on them are read. */
  member?: string | undefined;
  /** The screen the person is at now. */
  onScreen?: ((id: string) => void) | undefined;
};

/** A Design's screens, states and flows over the preview of one version. */
export function DesignViewer({
  artifactId,
  versionId,
  fallback,
  frameStateOf,
  outline = true,
  incomplete = false,
  playHint,
  screen,
  flow,
  opened,
  member,
  onScreen,
}: DesignViewerProps) {
  const discussion = useContext(PreviewDiscussionContext);
  const { preview, retry } = useDesignPreview(artifactId, versionId);
  const ready =
    preview.state !== "loading" &&
    preview.state !== "failed" &&
    preview.status.status === "ready";
  const onFacts = discussion?.onFacts;
  useEffect(() => {
    if (ready && member)
      onFacts?.({ member, picture: false, places: null, exact: "design" });
  }, [onFacts, ready, member]);
  if (preview.state === "loading")
    return (
      <div className="design-viewer">
        <PreviewLoading />
      </div>
    );
  if (preview.state === "failed")
    return (
      <div className="design-viewer">
        <FailureState failure={preview.failure} onRetry={retry} />
      </div>
    );
  const { status, session } = preview;
  if (status.status !== "ready" || !session) return <>{fallback}</>;
  return (
    <DesignBoard
      key={`${artifactId}/${versionId}`}
      design={status.design}
      session={session}
      frameStateOf={frameStateOf}
      outline={outline}
      incomplete={incomplete}
      playHint={playHint}
      screen={screen}
      flow={flow}
      focused={opened ?? false}
      onScreen={onScreen}
      marks={discussion?.marks}
    />
  );
}

/** The toolbar, outline and canvas over one open preview. */
export function DesignBoard({
  design,
  session,
  frameStateOf,
  frameKeyOf,
  outline,
  incomplete,
  playHint,
  places = false,
  focused = false,
  strip,
  screen,
  flow: startFlow,
  onScreen,
  marks,
}: {
  design: ArtifactDesign;
  /** Absent while no screen has arrived to preview. */
  session: HtmlPreviewSession | null;
  frameStateOf: DesignViewerProps["frameStateOf"];
  /** Names the contents a frame draws; a frame stays loaded while it holds. */
  frameKeyOf?: ((id: string) => string) | undefined;
  outline: boolean;
  incomplete: boolean;
  /** Why Play is off, when the reason is not a missing File. */
  playHint?: string | undefined;
  /** Give every screen its place in a grid, as while it is written. */
  places?: boolean;
  /** Open on one screen. */
  focused?: boolean;
  /** What is said about this version, under the toolbar. */
  strip?: ReactNode;
  screen?: string | undefined;
  flow?: string | undefined;
  onScreen?: ((id: string) => void) | undefined;
  /** Comments on this version; absent where none are read. */
  marks?: PlaceMarks | undefined;
}) {
  const destinations = useMemo(() => destinationsOf(design), [design]);
  const reducer = useMemo(() => selectionReducer(design), [design]);
  const [selection, dispatch] = useReducer(reducer, design, (of) => {
    let start = { ...initialSelection(of), focus: focused };
    if (startFlow) start = reducer(start, { type: "flow", id: startFlow });
    return screen && destinationsOf(of).has(screen)
      ? reducer(start, { type: "choose", id: screen })
      : start;
  });
  const report = useRef(onScreen);
  useEffect(() => {
    report.current = onScreen;
  });
  useEffect(() => report.current?.(selection.selected), [selection.selected]);
  const [root, setRoot] = useState<HTMLDivElement | null>(null);
  const { width } = useElementSize(root);
  const drawer = width > 0 && width < DRAWER_WIDTH;
  // Until the person opens or closes it, it follows the room `outline` stands for.
  const [chosen, setPinned] = useState<boolean | null>(null);
  const pinned = chosen ?? outline;
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [zoom, setZoom] = useState(1);
  const [scale, setScale] = useState(1);
  const [hand, setHand] = useState(false);
  const toggle = useRef<HTMLButtonElement>(null);
  const { play, focus } = selection;
  // Comment mode is separate from Play: it picks an element and activates nothing.
  const [chosenComment, setChosenComment] = useState(false);
  const commenting = !!marks && !play && (chosenComment || marks.relocating);
  const cancel = useRef(marks?.cancel);
  useEffect(() => {
    cancel.current = marks?.cancel;
  });
  const leaveComment = useCallback(() => {
    setChosenComment(false);
    cancel.current?.();
  }, []);
  const outlineOpen = !play && (drawer ? drawerOpen : pinned);
  const commented = useMemo(
    () =>
      new Map(
        [...destinations.keys()].flatMap((id) => {
          const count = commentsOn(marks?.pins, id);
          return count ? [[id, count] as const] : [];
        }),
      ),
    [destinations, marks],
  );

  const closeDrawer = useCallback(() => {
    setDrawerOpen(false);
    toggle.current?.focus();
  }, []);
  const stop = useCallback(() => {
    dispatch({ type: "stop" });
  }, []);
  useBackLayer(play, stop);
  useBackLayer(drawer && outlineOpen, closeDrawer);
  // Last, so Escape leaves comment mode before it closes anything else.
  useBackLayer(commenting, leaveComment);

  const choose = (id: string) => {
    dispatch({
      type: "choose",
      id,
      // A narrow view shows the chosen screen alone.
      ...(drawer && !play && { focus: true }),
    });
    if (drawer && drawerOpen) closeDrawer();
  };
  const onEscape = (event: KeyboardEvent) => {
    if (event.key !== "Escape" || event.defaultPrevented) return;
    if (commenting) leaveComment();
    else if (drawer && outlineOpen) closeDrawer();
    else if (play) stop();
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  return (
    <div
      ref={setRoot}
      className="design-viewer"
      data-drawer={drawer || undefined}
      onKeyDown={onEscape}
    >
      <DesignToolbar
        design={design}
        destinations={destinations}
        selection={selection}
        canGoBack={previousStep(design, selection) !== undefined}
        incomplete={incomplete}
        playHint={playHint}
        outlineOpen={outlineOpen}
        outlineToggle={toggle}
        onToggleOutline={() =>
          drawer ? setDrawerOpen(!drawerOpen) : setPinned(!pinned)
        }
        onMode={(mode) => {
          dispatch({ type: mode });
          setZoom(1);
        }}
        onFlow={(id) => dispatch({ type: "flow", id })}
        onChoose={choose}
        onPlay={() => {
          setZoom(1);
          leaveComment();
          dispatch({ type: "play" });
        }}
        onStop={stop}
        onBack={() => dispatch({ type: "back" })}
        onRestart={() => dispatch({ type: "restart" })}
      />
      {strip}
      <div className="design-body">
        {outlineOpen && (
          <>
            {drawer && (
              <button
                type="button"
                className="design-backdrop"
                aria-label="Dismiss outline"
                tabIndex={-1}
                onClick={closeDrawer}
              />
            )}
            <div
              className="design-outline-pane"
              // A drawer takes focus, so that the keyboard starts in it.
              ref={drawer ? focusSelected : undefined}
            >
              <DesignOutline
                design={design}
                destinations={destinations}
                selected={selection.selected}
                flow={selection.flow}
                commented={commented}
                onChoose={choose}
                onFlow={(id) => dispatch({ type: "flow", id })}
                onHide={() => (drawer ? closeDrawer() : setPinned(false))}
              />
            </div>
          </>
        )}
        <DesignCanvas
          design={design}
          destinations={destinations}
          session={session}
          selection={selection}
          places={places}
          frameKeyOf={frameKeyOf}
          zoom={zoom}
          hand={hand && !play}
          frameStateOf={frameStateOf}
          onScale={setScale}
          onChoose={choose}
          onFocusOn={(id) => {
            dispatch({ type: "choose", id, focus: true });
            setZoom(1);
          }}
          onReached={(reached) => {
            const id = matchDestination(destinations, reached);
            if (id) dispatch({ type: "reached", id });
          }}
          onStop={stop}
          marks={marks}
          comment={
            commenting
              ? {
                  leave: leaveComment,
                  pick: (destination, target) => {
                    setChosenComment(false);
                    dispatch({
                      type: "choose",
                      id: destination.id,
                      focus: true,
                    });
                    setZoom(1);
                    marks?.pick(
                      designPlace(design, destination, selection.flow, target),
                    );
                  },
                }
              : undefined
          }
        />
        {!play && (
          <div className="design-bar" role="group" aria-label="View">
            <span>
              <IconButton
                label="Select"
                size="icon-compact"
                aria-pressed={!hand && !commenting}
                onClick={() => {
                  setHand(false);
                  leaveComment();
                }}
              >
                <DesktopIcon name="MousePointer2" />
              </IconButton>
              <IconButton
                label="Pan"
                size="icon-compact"
                aria-pressed={hand}
                onClick={() => {
                  setHand(true);
                  leaveComment();
                }}
              >
                <DesktopIcon name="Hand" />
              </IconButton>
              {(marks || places) && (
                <IconButton
                  label="Pin a comment"
                  size="icon-compact"
                  disabled={!marks}
                  {...(!marks && {
                    title: "Comments can be pinned once the version is saved.",
                  })}
                  aria-pressed={commenting}
                  onClick={() => {
                    if (commenting) leaveComment();
                    else {
                      setHand(false);
                      setChosenComment(true);
                    }
                  }}
                >
                  <DesktopIcon name="MessageSquarePlus" />
                </IconButton>
              )}
            </span>
            <span>
              <IconButton
                label="Zoom out"
                size="icon-compact"
                disabled={zoom <= 0.5}
                onClick={() => setZoom(clampZoom(zoom - ZOOM_STEP))}
              >
                <DesktopIcon name="Minus" />
              </IconButton>
              <button
                type="button"
                className="design-zoom-value"
                aria-label={`Zoom ${Math.round(scale * 100)}%, fit to view`}
                onClick={() => setZoom(1)}
              >
                {Math.round(scale * 100)}%
              </button>
              <IconButton
                label="Zoom in"
                size="icon-compact"
                disabled={zoom >= 2.5}
                onClick={() => setZoom(clampZoom(zoom + ZOOM_STEP))}
              >
                <DesktopIcon name="Plus" />
              </IconButton>
              <i aria-hidden="true" />
              <IconButton
                label="Fit to view"
                size="icon-compact"
                onClick={() => setZoom(1)}
              >
                <DesktopIcon name="Scan" />
              </IconButton>
            </span>
          </div>
        )}
      </div>
      {commenting && (
        <p className="design-hint" role="status">
          {marks?.relocating
            ? "Choose a new location"
            : "Select a spot to comment"}{" "}
          · Esc to cancel
        </p>
      )}
      <span className="sr-only" role="status">
        {play ? `Playing: ${destinations.get(selection.selected)?.title}` : ""}
        {focus && !play ? destinations.get(selection.selected)?.title : ""}
      </span>
    </div>
  );
}

function focusSelected(pane: HTMLElement | null) {
  (
    pane?.querySelector<HTMLElement>("[aria-current]") ??
    pane?.querySelector<HTMLElement>("[data-row]")
  )?.focus();
}
