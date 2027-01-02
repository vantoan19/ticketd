import {
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { FailureState } from "@/components/ui/failure-alert";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import { keepDesignPlace, type DesignLastPlace } from "../last-place";
import { PreviewDiscussionContext, type AtWork } from "../preview-discussion";
import { ProposalContext } from "./canvas/proposal";
import { DesignBoard, type DesignBoardProps } from "./canvas/DesignBoard";
import { CanvasHeaderContext } from "./canvas/header";
import { TimeLineContext } from "./versions/context";
import { PicturePaneContext } from "./canvas/picture-pane";
import { BesideChatContext } from "./comments/beside";
import { CommentsContext } from "./comments/context";
import { HandContext } from "./hand/context";
import { useHand } from "./hand/use-hand";
import { keepAsComment } from "./hand/as-comment";
import { ReviewPanel } from "./hand/ReviewPanel";
import type { CanvasSlots } from "./canvas/canvas-context";
import { createTweakStore, TweakContext } from "./tweaks/context";
import { TweaksButton, TweaksPanel } from "./tweaks/Tweaks";
import { ChangesContext } from "./changes/context";
import { PinProbe } from "./changes/PinProbe";
import { useChanges } from "./changes/use-changes";
import { placeOn, useMovedPins } from "./changes/pin-moves";
import { useCanvasComments } from "./comments/use-canvas-comments";
import { SOLO_SCREEN, useSoloDesign } from "./SoloDesign";
import { useDesignPreview } from "./use-design";
import { DESIGN_SLOTS } from "./versions/slots";
import { DesignWorkProvider } from "./work/use-design-work";
import { useUnfinished } from "./work/use-unfinished";
import { useActions } from "./work/actions";
import { WorkContext } from "./work/context";
import { busy, phaseOf, doing } from "./work/phase";
import "./canvas/canvas.css";
import "./comments/comments.css";
import "./changes/changes.css";

export type DesignViewerProps = {
  artifactId: string;
  /** What the Design is called. */
  name?: string | undefined;
  versionId: string;
  /** The ordinary preview, shown for a version with no usable list of screens. */
  fallback?: ReactNode;
  /** A File of this version is missing, so it cannot be played. */
  incomplete?: boolean;
  /** Why Play is off. */
  playHint?: string;
  /** The screen to open at; absent to see everything. */
  screen?: string | undefined;
  /** The flow it is read in. */
  flow?: string | undefined;
  /** The File the screens are in, where comments on them are read. */
  member?: string | undefined;
  /** The screen the person is at now. */
  onScreen?: ((id: string) => void) | undefined;
  /** The page to open at; absent for the first. */
  page?: string | undefined;
  onPage?: ((id: string) => void) | undefined;
  /** An older version: its comments are read, none are written. */
  old?: boolean;
  /** Where the person was in this Artifact, when nothing names a screen. */
  resume?: DesignLastPlace | undefined;
  /** Set when the version may be one page without a list; names its screen. */
  solo?: string | undefined;
};

const SOLO_PLACE: DesignLastPlace = {
  version: "",
  latest: true,
  screen: SOLO_SCREEN,
};

/** Longer without another version, and the one shown is the one wanted. */
const REST_MS = 250;

function useSettled<T>(value: T, after: number) {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), after);
    return () => clearTimeout(timer);
  }, [value, after]);
  return settled;
}

/** A Design's screens, states and flows over the preview of one version. */
export function DesignViewer(props: DesignViewerProps) {
  const { artifactId, versionId, solo } = props;
  // Walking the versions passes many of them; only where you stop is loaded.
  const settled = useSettled(versionId, REST_MS);
  const read = useDesignPreview(
    artifactId,
    versionId,
    settled,
    solo !== undefined,
  );
  const { preview } = read;
  const found =
    preview.state === "open" && preview.status.status === "ready"
      ? preview.status.design
      : null;
  const alone = standsAlone(solo, preview);
  const titles = useMemo(
    () => (alone ? new Map([[SOLO_SCREEN, solo!]]) : titlesOf(found)),
    [found, alone, solo],
  );
  // Around the whole viewer: what is typed goes to whoever is at work.
  return (
    <DesignWorkProvider
      artifactId={found?.screens.length || alone ? artifactId : null}
      versionId={preview.state === "open" ? preview.versionId : versionId}
      titles={titles}
    >
      <Viewed {...props} {...read} settled={settled} />
    </DesignWorkProvider>
  );
}

/** Whether the version is one page without a list, which opens as one screen. */
const standsAlone = (
  solo: string | undefined,
  preview: ReturnType<typeof useDesignPreview>["preview"],
) =>
  solo !== undefined &&
  preview.state === "open" &&
  preview.status.status === "none" &&
  preview.session?.pages.length === 1;

const titlesOf = (design: ArtifactDesign | null) =>
  new Map(
    [...(design?.screens ?? []), ...(design?.states ?? [])].map(
      ({ id, title }) => [id, title],
    ),
  );

function Viewed({
  artifactId,
  name,
  versionId,
  fallback,
  incomplete = false,
  playHint,
  screen,
  flow,
  member,
  onScreen,
  page,
  onPage,
  old = false,
  resume,
  solo,
  preview,
  retry,
  settled,
}: DesignViewerProps &
  ReturnType<typeof useDesignPreview> & { settled: string }) {
  const discussion = useContext(PreviewDiscussionContext);
  const picture = useContext(PicturePaneContext);
  const timeLineOpen = !!useContext(TimeLineContext)?.open;
  const proposal = useContext(ProposalContext);
  const over = proposal?.over;
  // The proposed board replaces the saved board for the duration of review.
  // Its camera must not replace the place we return to, even on a new version.
  const [left, setLeft] = useState<DesignLastPlace>();
  const back = left ?? resume;
  const alone = standsAlone(solo, preview);
  const {
    design: soloDesign,
    probe,
    setRoom: setSoloRoom,
  } = useSoloDesign(
    alone && preview.state === "open" ? preview.session : null,
    preview.state === "open" ? preview.versionId : versionId,
    solo ?? "",
  );
  const ready =
    preview.state !== "loading" &&
    preview.state !== "failed" &&
    (preview.status.status === "ready" || alone);
  const onFacts = discussion?.onFacts;
  // The version on the canvas; the one asked for may still be read.
  const drawn = "versionId" in preview ? preview.versionId : versionId;
  // Only the time line walks past versions; one that arrives is not walked past.
  const stored = old && drawn !== settled;
  // One object for one version: every screen draws again when it changes.
  const pictures = useMemo(
    () => ({ artifactId, versionId: drawn, stored }),
    [artifactId, drawn, stored],
  );
  const saved =
    preview.state !== "loading" &&
    preview.state !== "failed" &&
    preview.status.status === "ready"
      ? preview.status.design
      : null;
  const hand = useHand({
    artifactId,
    versionId: drawn,
    // A single page takes words; its first save writes its list.
    design: saved ?? (alone ? (soloDesign ?? null) : null),
    old: old || timeLineOpen,
  });
  const board = useMemo(
    () => ({
      editable: hand.editable,
      writable: hand.writable,
      keep: hand.keep,
      propose: hand.propose,
      texts: hand.texts,
      values: hand.values,
      ask: hand.ask,
      undo: hand.actions.undo,
      redo: hand.actions.redo,
    }),
    [
      hand.editable,
      hand.writable,
      hand.keep,
      hand.propose,
      hand.texts,
      hand.values,
      hand.ask,
      hand.actions.undo,
      hand.actions.redo,
    ],
  );
  const session = preview.state === "open" ? preview.session : null;
  const changes = useChanges({
    artifactId,
    versionId: drawn,
    design: saved,
    session,
    old,
    // Comments of the version before are "older" ones on this one.
    pins: discussion?.marks && [
      ...discussion.marks.pins.map(({ locator, items }) => ({
        locator,
        ids: items?.map((each) => each.id) ?? [],
      })),
      ...(discussion.marks.older ?? []),
    ],
  });
  const moved = useMovedPins(drawn, discussion?.marks);
  // A comment the conversation asks for, made on another version, is looked for here.
  const asked = discussion?.ask;
  const place =
    asked?.at &&
    (asked.at.versionId === drawn
      ? asked.at.locator
      : placeOn(drawn, asked.id));
  const probed =
    asked?.at && place === undefined
      ? [
          ...(discussion?.marks?.older ?? []),
          {
            id: asked.id,
            locator: asked.at.locator,
            versionId: asked.at.versionId,
          },
        ]
      : discussion?.marks?.older;
  const comments = useCanvasComments({
    artifactId,
    versionId: drawn,
    member,
    design: hand.design ?? soloDesign ?? null,
    marks: moved,
    old,
    name,
  });
  const { choices, reviewing } = hand.actions;
  const design = hand.design;
  const commentable = !!comments.marks;
  const [tweaks] = useState(createTweakStore);
  /** The screen whose controls are open. */
  const [tweaking, setTweaking] = useState<string | null>(null);
  const stopTweaking = useCallback(() => setTweaking(null), []);
  const reviewed = reviewing && choices.length > 0;
  const { keep, drop, values, writable } = hand;
  const slots = useMemo<CanvasSlots>(
    () => ({
      ...DESIGN_SLOTS,
      overRight: (
        <>
          {DESIGN_SLOTS.overRight}
          {over}
          <ReviewPanel
            onComment={
              member && design && commentable
                ? (choice) =>
                    keepAsComment(
                      { artifactId, versionId: drawn, member, design },
                      choice,
                    )
                : undefined
            }
          />
        </>
      ),
      ...(writable &&
        design && {
          beforePlay: (at, closeOthers) => (
            <TweaksButton
              design={design}
              at={at}
              openAt={tweaking}
              onOpen={(screen) => {
                closeOthers();
                setTweaking(screen);
              }}
              onClose={stopTweaking}
            />
          ),
          overRightAt: (at, taken) =>
            at === tweaking &&
            at &&
            !taken &&
            !reviewed && (
              <TweaksPanel
                key={`${drawn}/${at}`}
                artifactId={artifactId}
                versionId={drawn}
                screen={at}
                design={design}
                values={values}
                keep={keep}
                drop={drop}
                onClose={stopTweaking}
              />
            ),
        }),
    }),
    [
      commentable,
      member,
      artifactId,
      drawn,
      design,
      writable,
      tweaking,
      stopTweaking,
      reviewed,
      values,
      keep,
      drop,
      over,
    ],
  );
  // A box belongs to one Design: it does not follow to another. Its words wait.
  const { close } = comments.context;
  useEffect(() => close, [close, artifactId]);
  // The conversation leads to a comment once its pin is on the canvas.
  const onCurrent = discussion?.onCurrent;
  const answered = useRef(0);
  useEffect(() => {
    if (!asked || answered.current === asked.n || drawn !== versionId) return;
    if (asked.at && asked.at.on !== drawn) return;
    // Not looked for yet, or its part is not here.
    if (place === undefined && asked.at) return;
    if (place === null) {
      answered.current = asked.n;
      discussion?.onMissing?.(asked.n);
      return;
    }
    // Not yet while the Design or its pins are still being read.
    if (!comments.context.openPin(asked.id, false, place)) return;
    answered.current = asked.n;
    discussion?.onAsked?.();
  });
  // The conversation answers by the same way as the field and the box.
  const setAnswerer = discussion?.setAnswerer;
  const { answer, writable: takesWords } = comments.context;
  useEffect(() => {
    setAnswerer?.(takesWords ? answer : null);
    return () => setAnswerer?.(null);
  });
  const opened = comments.context.open?.start.discussion_id ?? null;
  useEffect(() => onCurrent?.(opened), [onCurrent, opened]);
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
  const { status } = preview;
  const listed = status.status === "ready" && status.design.screens.length > 0;
  if (!listed && !alone)
    return (
      <>
        {over}
        {fallback}
      </>
    );
  const shown = listed
    ? (!timeLineOpen && hand.design) ||
      (status as { design: ArtifactDesign }).design
    : soloDesign;
  if (!shown)
    return (
      <div ref={setSoloRoom} className="design-viewer">
        <PreviewLoading />
        {probe}
      </div>
    );
  const proposed = proposal?.shown;
  const canvas = proposed ? (
    // What would be saved is looked at; nothing is pinned or edited on it.
    <DesignBoard
      key="proposed"
      design={proposed.design}
      session={proposed.session}
      pictures={null}
      pictureOf={proposed.pictureOf}
      screen={proposed.screen}
      frameStateOf={() => (proposed.session ? "ready" : "loading")}
      incomplete={!proposed.session}
      slots={slots}
    />
  ) : (
    <WorkBoard
      // An earlier version shows what it had, not what is being written.
      current={!old && listed && !timeLineOpen}
      zip={!!member?.toLowerCase().endsWith(".zip")}
      // The canvas keeps its place from one version to the next.
      key={`${artifactId}/${picture ? "picture" : ""}`}
      version={drawn}
      old={old}
      design={shown}
      hand={timeLineOpen ? undefined : board}
      session={session}
      // Without a list there are no screen pictures to ask for.
      pictures={listed ? pictures : null}
      incomplete={incomplete}
      playHint={playHint}
      screen={left ? undefined : screen}
      // One screen without a list is what it opens at.
      resume={listed ? back : (back ?? SOLO_PLACE)}
      onStay={(place) => {
        const saved = { version: drawn, latest: !old, ...place };
        setLeft(saved);
        keepDesignPlace(artifactId, saved);
      }}
      flow={flow}
      onScreen={onScreen}
      page={left ? undefined : page}
      onPage={onPage}
      marks={comments.marks}
      // The field stands for your unsaved edits too.
      slots={slots}
      // A newer version's notice sits above the canvas. Only its preview
      // (the proposed board above) has a panel at the right.
      reserve={reviewed || (tweaking !== null && window.innerWidth > 640)}
    />
  );
  return (
    <CommentsContext.Provider value={comments.marks ? comments.context : null}>
      <HandContext.Provider value={hand.actions}>
        <ChangesContext.Provider
          value={comments.marks && !timeLineOpen ? changes : null}
        >
          <TweakContext.Provider value={tweaks}>{canvas}</TweakContext.Provider>
          {/* The page of another version says its size before it is shown. */}
          {probe}
          {discussion?.onDoing && <ReportWork report={discussion.onDoing} />}
          {session && listed && (
            <PinProbe
              artifactId={artifactId}
              versionId={drawn}
              design={(status as { design: ArtifactDesign }).design}
              session={session}
              pins={probed}
            />
          )}
        </ChangesContext.Provider>
      </HandContext.Provider>
    </CommentsContext.Provider>
  );
}

/** Tells the conversation who is at work, in the canvas's words. */
function ReportWork({ report }: { report: (atWork: AtWork) => void }) {
  const work = useContext(WorkContext);
  const actions = useActions(work);
  const comments = useContext(CommentsContext);
  const inChat = !!useContext(BesideChatContext);
  const fieldStops = inChat ? undefined : comments?.send.working?.chat_id;
  const jobs = (work?.jobs ?? []).filter((job) => busy(phaseOf(job)));
  const atWork = new Map(
    jobs.map((job) => [
      job.chat_id,
      {
        words: phaseOf(job) === "asks" ? "needs you" : doing(job, work!),
        since: job.since,
        stop:
          job.chat_id === fieldStops ? undefined : () => void actions.stop(job),
      },
    ]),
  );
  const key = JSON.stringify(
    [...atWork].map(([chat, each]) => [
      chat,
      each.words,
      each.since,
      !!each.stop,
    ]),
  );
  const told = useRef("");
  useEffect(() => {
    if (told.current === key) return;
    told.current = key;
    report(atWork);
  });
  useEffect(
    () => () => {
      told.current = "";
      report(new Map());
    },
    [report],
  );
  return null;
}

/** The board of a version, with what an Agent has made of it so far on top. */
function WorkBoard({
  current,
  design,
  ...board
}: DesignBoardProps & { current: boolean }) {
  const unfinished = useUnfinished(design);
  const shown = current ? unfinished : null;
  const state = useContext(CanvasHeaderContext)?.state;
  const work = useContext(WorkContext);
  const working = work?.jobs.some((job) => busy(phaseOf(job)));
  return (
    <>
      {shown && !working && state && createPortal("Unfinished", state)}
      <DesignBoard
        {...board}
        design={shown?.design ?? design}
        handed={shown ?? undefined}
      />
    </>
  );
}
