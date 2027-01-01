/**
 * Discussion of a Design: one conversation between the person and the Agents, with a
 * chapter for each version. It opens at the newest words and loads older ones on the
 * way up.
 */
import {
  useEffect,
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Time } from "@/components/ui/time";
import type {
  DesignTalkPage,
  TalkEntry,
  TalkFilter,
} from "@/lib/api/design-conversation";
import { artifactDesign } from "@/lib/api/artifact-design";
import { useSentHere } from "../comments/on-the-way";
import { useDesignQuestions } from "../questions/use-questions";
import { Entry, type Doing } from "./Entry";
import { TalkContext, type TalkActions, type TalkScreen } from "./actions";
import { useTalk } from "./use-talk";
import "@/features/discussions/discussions.css";
import "./talk.css";

/** This far from the end still counts as reading the end. */
const AT_END = 40;
/** This close to the top, the earlier words are read. */
const NEAR_TOP = 160;

type Chapter = { versionId: string | null; entries: TalkEntry[] };

/** The entries of a page, chapter by chapter, in their order. */
function chaptersOf(entries: TalkEntry[]) {
  const chapters: Chapter[] = [];
  for (const entry of entries) {
    const last = chapters.at(-1);
    if (last?.versionId === entry.version_id) last.entries.push(entry);
    else chapters.push({ versionId: entry.version_id, entries: [entry] });
  }
  return chapters;
}

/** Arrows go from message to message. */
function walk(event: KeyboardEvent<HTMLDivElement>) {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const items = [
    ...event.currentTarget.querySelectorAll<HTMLElement>("[data-talk-item]"),
  ];
  const at = items.indexOf(event.target as HTMLElement);
  const next = items[at + (event.key === "ArrowDown" ? 1 : -1)];
  if (at < 0 || !next) return;
  event.preventDefault();
  next.focus();
}

const NO_SCREENS: TalkScreen[] = [];

/** The names of the screens of the version on the canvas. */
function useScreens(artifactId: string, versionId: string) {
  const [screens, setScreens] = useState(NO_SCREENS);
  useEffect(() => {
    let cancelled = false;
    void artifactDesign.status(artifactId, versionId).then(
      (found) => {
        if (!cancelled && found.status === "ready")
          setScreens(found.design.screens);
      },
      // Without the list the words are only words.
      () => {},
    );
    return () => {
      cancelled = true;
    };
  }, [artifactId, versionId]);
  return screens;
}

export type DesignTalkProps = Omit<
  TalkActions,
  "versionNumber" | "questions" | "screens"
> & {
  /** The version on the canvas: the conversation follows it. */
  versionId: string;
  /** The comment that is open on the canvas. */
  current?: string | null;
  /** What the Discussion button counts: "Open" says the same. */
  open?: number;
  /** An earlier version is looked at, or the time line is open: its chapter stands out. */
  looking?: boolean;
  changed?: string;
  doing?: Doing;
  onClose: () => void;
  onReviewSave?: (() => void) | undefined;
  /** The field, or what stands in its place. */
  footer?: ReactNode;
};

export function DesignTalk({
  versionId,
  current = null,
  open,
  looking = false,
  changed,
  doing = () => undefined,
  onClose,
  onReviewSave,
  footer,
  ...given
}: DesignTalkProps) {
  const questions = useDesignQuestions(given.artifactId);
  const screens = useScreens(given.artifactId, versionId);
  const actions = { ...given, questions, screens };
  const [filter, setFilter] = useState<TalkFilter>("all");
  const sent = useSentHere(given.artifactId);
  const { page, failure, loadOlder, reload } = useTalk(
    actions.artifactId,
    filter,
    changed,
    sent,
  );
  return (
    <aside
      className="document-discussions artifact-discussions design-talk"
      aria-label="Discussion"
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.defaultPrevented) return;
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }}
    >
      <header className="discussion-bar">
        <h2>Discussion</h2>
        <div className="discussion-bar-actions">
          <SegmentedControl
            aria-label="Discussions shown"
            variant="filter"
            value={filter}
            onValueChange={setFilter}
            options={[
              { value: "all", label: "All" },
              {
                value: "open",
                label: "Open",
                ...(page && { count: open ?? page.open }),
              },
              { value: "resolved", label: "Resolved" },
            ]}
          />
          <IconButton
            label="Close Discussion"
            size="icon-control"
            onClick={onClose}
          >
            <DesktopIcon name="X" />
          </IconButton>
        </div>
      </header>
      {onReviewSave && (
        <div className="design-talk-recovery">
          <Button variant="outline" size="compact" onClick={onReviewSave}>
            Review competing saves
          </Button>
        </div>
      )}
      {failure && (
        <FailureAlert size="compact" failure={failure} onRetry={reload} />
      )}
      <Conversation
        // Another filter is another list: it opens at its end.
        key={filter}
        page={page}
        sent={sent}
        filter={filter}
        actions={actions}
        versionId={versionId}
        current={current}
        looking={looking}
        doing={doing}
        loadOlder={loadOlder}
      />
      <div className="discussion-foot">{footer}</div>
    </aside>
  );
}

function Conversation({
  page,
  sent,
  filter,
  actions,
  versionId,
  current,
  looking,
  doing,
  loadOlder,
}: {
  page: DesignTalkPage | undefined;
  sent: number;
  filter: TalkFilter;
  actions: Omit<TalkActions, "versionNumber">;
  versionId: string;
  current: string | null;
  looking: boolean;
  doing: Doing;
  loadOlder: () => void;
}) {
  const scroll = useRef<HTMLDivElement>(null);
  const [away, setAway] = useState(false);
  const lastSend = useRef(sent);
  // Where the person reads: at the end, or a distance from it that stays.
  const place = useRef({ atEnd: true, fromEnd: 0, first: "", height: 0 });
  const measure = useCallback(() => {
    const element = scroll.current;
    if (!element) return;
    const fromEnd =
      element.scrollHeight - element.scrollTop - element.clientHeight;
    place.current.atEnd = fromEnd < AT_END;
    place.current.fromEnd = element.scrollHeight - element.scrollTop;
    place.current.height = element.scrollHeight;
    setAway(fromEnd >= AT_END);
    if (element.scrollTop < NEAR_TOP && element.scrollHeight > 0) loadOlder();
  }, [loadOlder]);
  const toEnd = () => {
    const element = scroll.current;
    if (element) element.scrollTop = element.scrollHeight;
    measure();
  };

  useLayoutEffect(() => {
    const element = scroll.current;
    if (!element || !page) return;
    if (lastSend.current !== sent) {
      place.current.atEnd = true;
      lastSend.current = sent;
    }
    const first = page.entries[0]?.cursor ?? "";
    if (place.current.atEnd) element.scrollTop = element.scrollHeight;
    // Earlier words came in above: what is read stays where it is.
    else if (place.current.first !== first)
      element.scrollTop = element.scrollHeight - place.current.fromEnd;
    place.current.first = first;
    measure();
  }, [page, measure, sent]);

  // The conversation follows the version on the canvas.
  const followed = useRef(versionId);
  const loaded = page?.entries.some((entry) => entry.version_id === versionId);
  useLayoutEffect(() => {
    if (followed.current === versionId || !page) return;
    const heading = scroll.current?.querySelector(
      `[data-chapter="${CSS.escape(versionId)}"]`,
    );
    if (!heading) {
      if (!loaded) loadOlder();
      return;
    }
    followed.current = versionId;
    heading.scrollIntoView({ block: "start" });
    measure();
  }, [versionId, page, loaded, loadOlder, measure]);

  // The field below grows and shrinks: who reads the end keeps reading it.
  useLayoutEffect(() => {
    const element = scroll.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (place.current.atEnd) element.scrollTop = element.scrollHeight;
    });
    observer.observe(element);
    if (element.firstElementChild) observer.observe(element.firstElementChild);
    return () => observer.disconnect();
  }, []);

  // A pin opened on the canvas brings its words into sight.
  useLayoutEffect(() => {
    if (!current) return;
    scroll.current
      ?.querySelector(`[data-discussion="${CSS.escape(current)}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [current]);

  const versions = new Map(
    page?.chapters.map((chapter) => [chapter.version_id, chapter]),
  );
  const value: TalkActions = {
    ...actions,
    versionNumber: (id) => versions.get(id)?.number,
  };
  return (
    <TalkContext value={value}>
      <div
        ref={scroll}
        className="discussion-scroll"
        onScroll={measure}
        onKeyDown={walk}
      >
        <div className="discussion-body">
          {page && !page.entries.length && (
            <p className="talk-none">
              {filter === "open" ? "Nothing is open." : "Nothing here yet."}
            </p>
          )}
          {page &&
            chaptersOf(page.entries).map((chapter) => {
              const version =
                chapter.versionId && versions.get(chapter.versionId);
              const heading = version
                ? `Version ${version.number}${version.note ? `: ${version.note}` : ""}`
                : "Next version";
              const said = chapter.entries.filter(
                (entry) => entry.body.kind !== "chapter",
              );
              return (
                <section key={chapter.versionId ?? "next"}>
                  <h3 data-chapter={chapter.versionId ?? undefined}>
                    {version ? (
                      <button
                        type="button"
                        className="talk-chapter"
                        aria-label={`Show ${heading}`}
                        aria-current={
                          version.version_id === versionId || undefined
                        }
                        data-marked={
                          (looking && version.version_id === versionId) ||
                          undefined
                        }
                        onClick={() => actions.showVersion(version.version_id)}
                      >
                        <b>v{version.number}</b>
                        <span>{version.note}</span>
                        <Time
                          value={version.at}
                          format="compact"
                          focusable={false}
                        />
                      </button>
                    ) : (
                      <span className="talk-chapter">
                        <b>Next version</b>
                      </span>
                    )}
                  </h3>
                  {said.length > 0 && (
                    <ol className="talk-part" aria-label={heading}>
                      {said.map((entry) => (
                        <li key={entry.key} data-talk-item tabIndex={0}>
                          <Entry
                            entry={entry}
                            doing={doing}
                            current={current}
                          />
                        </li>
                      ))}
                    </ol>
                  )}
                </section>
              );
            })}
        </div>
      </div>
      {away && (
        <div className="talk-latest">
          <Button variant="outline" size="compact" onClick={toEnd}>
            <DesktopIcon name="ArrowDown" size={14} />
            Jump to latest
          </Button>
        </div>
      )}
    </TalkContext>
  );
}
