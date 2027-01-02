/**
 * A Design's unfinished work met a newer version: say so over the canvas,
 * then show what both make together and ask only where both changed the same thing.
 */
import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { flushSync } from "react-dom";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  artifactAttempts,
  type ArtifactAttemptDetail,
  type ArtifactCombined,
  type CombineChoice,
  type CombineDecisions,
  type CombineSide,
} from "@/lib/api/artifact-attempts";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { ArtifactView } from "@/lib/api/artifacts";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";
import { CanvasNotice, CanvasPanel } from "../design/canvas/floats";
import { ProposalContext, type Proposal } from "../design/canvas/proposal";
import { LivePage } from "../design/canvas/LivePage";
import {
  useScreenPicture,
  type ScreenSource,
} from "../design/canvas/use-screen-picture";
import { destinationsOf } from "../design/design-model";
import { useDesignPreview } from "../design/use-design";
import { useAttemptPreview } from "./use-attempt-preview";
import "./writing.css";

/** How wide the two pictures of a choice are. */
const PICTURE_WIDTH = 112;
/** A phone screen is shown whole, so what differs at its foot can be seen. */
const PICTURE_HEIGHT = 244;

export function NewerDesign({
  detail,
  view,
  onLater,
  onSaved,
  onFocusTarget,
  children,
}: {
  /** The viewer of the version that is current. */
  children: ReactNode;
  detail: (ArtifactAttemptDetail & { design: ArtifactDesign }) | null;
  /** The Artifact at its current version. */
  view: ArtifactView;
  onLater: () => void;
  onSaved: (artifactId: string, versionId: string) => void;
  onFocusTarget?: ((element: HTMLElement | null) => void) | undefined;
}) {
  const attemptId = detail?.id ?? "";
  const [shownAttempt, setShownAttempt] = useState(attemptId);
  const [reviewedVersion, setReviewedVersion] = useState(
    view.current_version_id,
  );
  const [combining, setCombining] = useState(false);
  const [decisions, setDecisions] = useState<CombineDecisions>({});
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<FailureDescription | null>(null);
  const [moved, setMoved] = useState(false);
  if (shownAttempt !== attemptId) {
    setShownAttempt(attemptId);
    setCombining(false);
    setDecisions({});
    setBusy(false);
    setFailed(null);
    setMoved(false);
  }
  if (reviewedVersion !== view.current_version_id) {
    setReviewedVersion(view.current_version_id);
    setDecisions({});
    if (combining) setMoved(true);
  }
  const apply = useRef<HTMLButtonElement>(null);
  const panelElement = useRef<HTMLElement>(null);
  const setApply = useCallback(
    (button: HTMLButtonElement | null) => {
      apply.current = button;
      onFocusTarget?.(button);
    },
    [onFocusTarget],
  );
  const setPanel = useCallback(
    (panel: HTMLElement | null) => {
      panelElement.current = panel;
      onFocusTarget?.(panel);
    },
    [onFocusTarget],
  );
  const review = (open: boolean) => {
    flushSync(() => setCombining(open));
    (open ? panelElement.current : apply.current)?.focus();
  };
  const { combined, ready, failure, again } = useCombined(
    attemptId,
    view.current_version_id,
    decisions,
  );
  // The unfinished work as it is, for the notice and for its side of a choice.
  const contents = useMemo(() => {
    if (!detail) return new Map<string, string>();
    const files = new Map(
      detail.files.map((file) => [file.name, file.locator]),
    );
    return new Map(
      detail.parts.map((part) => [
        part.screen.id,
        part.files.map((name) => files.get(name)).join("\n"),
      ]),
    );
  }, [detail]);
  const work = useAttemptPreview(attemptId, contents);
  const seen = useMemo(
    () =>
      combining && combined
        ? new Map([["all", combined.candidate]])
        : new Map<string, string>(),
    [combining, combined],
  );
  // Another view may have made a different choice for the same attempt.
  // Open only our candidate. Retry combines again to restore its files first.
  const openCombined = useMemo(
    () =>
      combined &&
      ((id: string) =>
        artifactAttempts.openCombinedPreview(id, combined.candidate)),
    [combined],
  );
  const result = useAttemptPreview(attemptId, seen, openCombined);

  // The preview hook keeps its previous session while another one opens.
  const preview = result.screens === seen ? result.session : null;
  const screen = combined?.choices
    .flatMap((choice) => choice.screens)
    .find(
      (id) =>
        combined.design.screens.some((item) => item.id === id) ||
        combined.design.states.some((item) => item.id === id),
    );
  // A session can be issued before another reviewer replaces the candidate.
  // A screen choice needs its live page, not just an open session or a cover.
  const [display, setDisplay] = useState<{ token: string; drawn: boolean }>();
  const token = preview?.token;
  const drawn = display?.token === token ? display?.drawn : undefined;
  const onDisplay = useCallback(
    (shown: boolean) => {
      if (token) setDisplay({ token, drawn: shown });
    },
    [token],
  );
  useEffect(() => {
    if (!screen || !token || drawn !== undefined) return;
    // A replaced page can fail before its bridge starts.
    const timer = setTimeout(() => onDisplay(false), 15_000);
    return () => clearTimeout(timer);
  }, [screen, token, drawn, onDisplay]);
  const previewError =
    !preview && result.failure
      ? describeFailure(result.failure.reason, "preview the combined changes")
      : token && drawn === false
        ? describeFailure(
            new Error(
              "The selected screen did not load. Try the preview again.",
            ),
            "preview the combined changes",
            { readable: true },
          )
        : null;
  const wrote = useWrote();
  // One ID for one intent, so that trying again after a lost reply returns it.
  const request = useRef({ intent: "", id: "" });
  const requestFor = (intent: string) => {
    const key = `${attemptId}/${intent}`;
    if (request.current.intent !== key)
      request.current = { intent: key, id: crypto.randomUUID() };
    return request.current.id;
  };
  async function save(
    intent: string,
    choice: Parameters<typeof artifactAttempts.finish>[2],
  ) {
    if (!detail || busy) return;
    setBusy(true);
    setFailed(null);
    try {
      const saved = await artifactAttempts.finish(
        requestFor(intent),
        detail.id,
        choice,
      );
      await wrote();
      if (saved.status !== "conflict")
        return onSaved(saved.artifact_id, saved.version_id);
      setMoved(true);
      setDecisions({});
      again();
    } catch (reason) {
      setFailed(describeFailure(reason, `save v${detail.number}`));
    }
    setBusy(false);
  }

  const current = combined?.current_number ?? view.current_number;
  const who = detail?.agent ?? "this work";
  const problem = failed ?? failure;

  const notice = combined && !combining && (
    <CanvasNotice
      className="design-recovery-notice"
      title={`${view.title} changed`}
      sentence={`${combined.current_agent ?? "You"} saved v${current} while ${who} worked from v${combined.starting_number}. Both versions are safe.`}
      actions={[
        {
          label: "Apply to current",
          node: (
            <Button
              ref={setApply}
              size="compact"
              disabled={busy}
              onClick={() => review(true)}
            >
              Apply to current
            </Button>
          ),
        },
        {
          label: "Make a separate alternative",
          node: (
            <Button
              variant="edge"
              size="compact"
              busy={busy}
              onClick={() =>
                void save("alternative", {
                  kind: "alternative",
                  title: `${view.title} alternative`,
                })
              }
            >
              Make a separate alternative
            </Button>
          ),
        },
      ]}
      onClose={onLater}
    />
  );
  const open = combined?.choices.filter((choice) => !choice.chosen).length;
  const panel = detail && combining && combined && (
    <CanvasPanel
      ref={setPanel}
      title="Preview combined changes"
      onClose={() => review(false)}
    >
      <div className="combine-body">
        <p>
          {combineSentence(combined, current)}
          {moved && ` v${current} was saved meanwhile, so look again.`}
        </p>
        {combined.removed.length > 0 && (
          <p>
            {combined.removed.join(", ")}: the File was removed, so there is no
            preview of it.
          </p>
        )}
        {combined.choices.map((choice) => (
          <Choice
            key={choice.id}
            choice={choice}
            view={view}
            yours={{
              design: detail.design,
              session: work.session,
              source: (id) => {
                const screen =
                  detail.design.states.find((state) => state.id === id)
                    ?.screen ?? id;
                const files = contents.get(screen);
                return files === undefined
                  ? null
                  : { attemptId: detail.id, contents: files };
              },
            }}
            current={current}
            agent={detail.agent}
            onChoose={(side) =>
              setDecisions((now) => ({ ...now, [choice.id]: side }))
            }
          />
        ))}
      </div>
      {problem && <FailureAlert size="compact" failure={problem} />}
      {previewError && (
        <FailureAlert size="compact" failure={previewError} onRetry={again} />
      )}
      <footer className="combine-end">
        <Button variant="ghost" size="compact" onClick={() => review(false)}>
          Back
        </Button>
        <Button
          size="compact"
          busy={busy}
          disabled={!ready || !preview || (!!screen && !drawn) || open !== 0}
          onClick={() =>
            void save(`${current}/${combined.candidate}`, {
              kind: "combined",
              version_id: combined.current_version_id,
              candidate: combined.candidate,
              decisions,
            })
          }
        >
          Save version
        </Button>
      </footer>
    </CanvasPanel>
  );

  const proposal: Proposal | null = detail && {
    over: panel || notice,
    ...(combining &&
      combined && {
        shown: {
          design: combined.design,
          session: preview,
          pictureOf: (id: string) => {
            const side = combined.whole[id];
            const screen =
              combined.design.states.find((state) => state.id === id)?.screen ??
              id;
            return {
              source:
                side === "theirs"
                  ? { artifactId: view.id, versionId: view.current_version_id }
                  : side === "yours"
                    ? {
                        attemptId: detail.id,
                        contents: contents.get(screen) ?? "",
                      }
                    : null,
              // One put together from both is nobody's picture.
              runs: !side,
              earlier: {
                artifactId: view.id,
                versionId: view.current_version_id,
                stored: true,
              },
            };
          },
          screen,
          onDisplay,
        },
      }),
  };
  return (
    <>
      {!combining && problem && (
        <FailureAlert size="compact" failure={problem} />
      )}
      <ProposalContext.Provider value={proposal}>
        {children}
      </ProposalContext.Provider>
    </>
  );
}
function combineSentence(combined: ArtifactCombined, current: number) {
  const { length } = combined.choices;
  if (!length) return `Your changes and v${current} fit together.`;
  return length === 1
    ? "The other changes fit together. Choose one side."
    : `The other changes fit together. Choose a side ${length} times.`;
}

/** The combined candidate, made again when current or a choice changes. */
function useCombined(
  attemptId: string,
  currentVersion: string,
  decisions: CombineDecisions,
) {
  const [result, setResult] = useState<{
    attemptId: string;
    combined: ArtifactCombined;
    decisions: CombineDecisions;
    count: number;
  }>();
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [count, setCount] = useState(0);
  // Each call replaces the candidate, so they run one after another.
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  useEffect(() => {
    if (!attemptId) return;
    let cancelled = false;
    queue.current = queue.current.then(() => {
      if (cancelled) return;
      return artifactAttempts.combine(attemptId, decisions).then(
        (next) => {
          if (cancelled) return;
          setFailure(null);
          setResult({ attemptId, combined: next, decisions, count });
        },
        (reason) =>
          !cancelled &&
          setFailure(describeFailure(reason, "combine the two versions")),
      );
    });
    return () => {
      cancelled = true;
    };
  }, [attemptId, currentVersion, decisions, count]);
  const matching = result?.attemptId === attemptId ? result : undefined;
  return {
    combined: matching?.combined,
    ready:
      !!matching &&
      matching.combined.current_version_id === currentVersion &&
      matching.decisions === decisions &&
      matching.count === count,
    failure: attemptId ? failure : null,
    again: () => setCount((n) => n + 1),
  };
}

type Shown = {
  design: ArtifactDesign;
  session: HtmlPreviewSession | null;
  source: (screen: string) => ScreenSource | null;
};

function Choice({
  choice,
  view,
  yours,
  current,
  agent,
  onChoose,
}: {
  choice: CombineChoice;
  view: ArtifactView;
  yours: Shown;
  current: number;
  agent: string | null;
  onChoose: (side: CombineSide) => void;
}) {
  const name = useId();
  const option = (side: CombineSide, words: string, from: string) => (
    <label>
      <input
        type="radio"
        name={name}
        checked={choice.chosen === side}
        disabled={side === "yours" ? !choice.can_yours : !choice.can_theirs}
        onChange={() => onChoose(side)}
      />
      <span>{words}</span>
      <small>{from}</small>
    </label>
  );
  // Words are read in their rows; anything else is looked at too.
  const words = choice.subject === "text" || choice.subject === "button text";
  const screen = words ? undefined : choice.screens[0];
  const now = `v${current}`;
  const mine = agent ?? "You";
  return (
    <fieldset className="combine-choice">
      <legend>
        {choice.title} · {choice.subject}
      </legend>
      {option("theirs", choice.theirs, now)}
      {option("yours", choice.yours, mine)}
      {screen && (
        <Pictures
          view={view}
          yours={yours}
          screen={screen}
          names={[now, mine]}
        />
      )}
    </fieldset>
  );
}

/** The screen as each side has it. */
function Pictures({
  view,
  yours,
  screen,
  names,
}: {
  view: ArtifactView;
  yours: Shown;
  screen: string;
  /** As the rows above the pictures call the two sides. */
  names: [string, string];
}) {
  const { preview } = useDesignPreview(view.id, view.current_version_id);
  const saved = { artifactId: view.id, versionId: view.current_version_id };
  const theirs: Shown | null =
    preview.state === "open" && preview.status.status === "ready"
      ? {
          design: preview.status.design,
          session: preview.session,
          source: () => saved,
        }
      : null;
  return (
    <div className="combine-pictures">
      <Picture label={names[0]} shown={theirs} screen={screen} />
      <Picture
        label={names[1]}
        shown={yours}
        screen={screen}
        earlier={
          theirs?.design && destinationsOf(theirs.design).has(screen)
            ? saved
            : null
        }
      />
    </div>
  );
}

function Picture({
  label,
  shown,
  screen,
  earlier = null,
}: {
  label: string;
  shown: Shown | null;
  screen: string;
  earlier?: ScreenSource | null;
}) {
  const item = shown && destinationsOf(shown.design).get(screen);
  const scale = item ? PICTURE_WIDTH / item.screen.width : 1;
  const { url } = useScreenPicture(
    shown?.source(screen) ?? earlier,
    screen,
    item ? PICTURE_WIDTH : null,
    earlier,
  );
  return (
    <figure>
      <div
        style={{
          width: PICTURE_WIDTH,
          height: item
            ? Math.min(item.screen.height * scale, PICTURE_HEIGHT)
            : PICTURE_HEIGHT,
        }}
      >
        {url ? (
          <img src={url} alt="" />
        ) : (
          item && <span>Preview unavailable</span>
        )}
        {item && shown.session ? (
          <LivePage
            key={shown.session.token}
            label={`${label}: ${item.title}`}
            session={shown.session}
            item={item}
            style={{
              width: item.screen.width,
              height: item.screen.height,
              transform: `scale(${scale})`,
            }}
          />
        ) : (
          shown && !item && <span>Removed</span>
        )}
      </div>
      <figcaption>{label}</figcaption>
    </figure>
  );
}
