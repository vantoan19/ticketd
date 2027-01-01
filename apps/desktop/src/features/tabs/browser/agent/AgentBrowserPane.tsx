import {
  useContext,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { IconButton } from "@/components/ui/icon-button";
import { Kbd } from "@/components/ui/kbd";
import { Spinner } from "@/components/ui/spinner";
import { Tooltip } from "@/components/ui/tooltip";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { AgentBrowser } from "@/lib/api/agent-browsers";
import type { AgentBrowserControl } from "@/lib/api/bindings/AgentBrowserControl";
import type { AgentBrowserEnded } from "@/lib/api/bindings/AgentBrowserEnded";
import {
  CircleCheck,
  CirclePause,
  CircleStop,
  Clock,
  Columns2,
  FileText,
  Maximize2,
  Minimize2,
  TriangleAlert,
} from "@/lib/icons";
import { useVisible } from "@/lib/workspace-reads/visibility-context";
import { BrowserActor } from "./actor";
import { createInputQueue } from "./input-queue";
import { PageInput } from "./PageInput";
import { Picture } from "./Picture";
import {
  AgentBrowserClientContext,
  isEnded,
  loadAgentBrowserClient,
  useAgentBrowsers,
} from "./store";
import "../browser-tab.css";
import "./agent-browser.css";

type Props = {
  browserId: string;
  agent: string | null;
  harness: { id: string; name: string };
  /** The tab is in front. */
  active: boolean;
  onClose: () => void;
} & Places;

/** What a pane offers because there is a second browser. */
type Places = {
  /** Goes to both browsers, or back to one. */
  both?: { label: string; run: () => void } | undefined;
  /** Given while the pane is one of two. */
  pair?:
    | {
        big: boolean;
        /** The other one is enlarged: this one keeps only its two lines. */
        folded: boolean;
        toggle: () => void;
        chat: ReactNode;
      }
    | undefined;
};

/**
 * A button that goes away while it holds the focus hands it to the one that
 * took its place, and never to Stop while there is another. Somebody who was
 * typing gets the pane itself: their next key must not press anything.
 */
function useKeptFocus(active: boolean) {
  const section = useRef<HTMLElement>(null);
  const held = useRef<{ element: Element; at: number } | null>(null);
  const controls = () => [
    ...section.current!.querySelectorAll<HTMLElement>("button, textarea"),
  ];
  useLayoutEffect(() => {
    const last = held.current;
    if (!last || last.element.isConnected || !active) return;
    held.current = null;
    if (document.activeElement !== document.body) return;
    if (last.element.matches("textarea, .ab-stage"))
      return section.current!.focus();
    const all = controls();
    let at = Math.min(last.at, all.length - 1);
    if (all[at]?.hasAttribute("data-stop") && all.length > 1)
      at += at > 0 ? -1 : 1;
    all[at]?.focus();
  });
  return {
    ref: section,
    onFocus: ({ target }: { target: HTMLElement }) => {
      held.current = { element: target, at: controls().indexOf(target) };
    },
  };
}

type Body = { icon: ReactNode; title: string; description: string };

/** Why the browser is gone: the icon, the title and one sentence. */
function endedBody(
  why: AgentBrowserEnded | "gone",
  name: string,
  checked: string,
): Body {
  const gone = "The page is gone.";
  switch (why) {
    case "closed":
      return {
        icon: <CircleCheck />,
        title: `${name} is done`,
        description: checked ? `${checked}. ${gone}` : gone,
      };
    case "stopped":
      return {
        icon: <CircleStop />,
        title: "You stopped it",
        description: `${name} can’t use this browser again. ${gone}`,
      };
    case "turn_over":
      return {
        icon: <CircleCheck />,
        title: "The Turn is over",
        description: `${name}’s browser closed with it. ${gone}`,
      };
    case "unused":
      return {
        icon: <Clock />,
        title: "Closed after a while",
        description: `Nobody used it for a while. ${gone}`,
      };
    case "locked":
      return {
        icon: <CircleStop />,
        title: "Closed when Windows locked",
        description: `ticketd closes agents’ browsers on a locked computer. ${gone}`,
      };
    case "quitting":
      return {
        icon: <CircleStop />,
        title: "ticketd closed it",
        description: `ticketd quit, restarted or opened another Workspace. ${gone}`,
      };
    case "not_allowed":
      return {
        icon: <CircleStop />,
        title: "The site isn’t allowed any more",
        description: `You took back ${name}’s permission for it. ${gone}`,
      };
    case "site_changed":
      return {
        icon: <TriangleAlert />,
        title: "The site changed",
        description: `Its server restarted or brought another build. ${gone}`,
      };
    case "failed":
      return {
        icon: <TriangleAlert />,
        title: "The browser stopped working",
        description: `The browser or its driver failed. ${gone}`,
      };
    case "not_opened":
      return {
        icon: <TriangleAlert />,
        title: "The browser didn’t open",
        description: `${name} got no page.`,
      };
    case "gone":
      return {
        icon: <CircleStop />,
        title: "This browser is closed",
        description: gone,
      };
  }
}

function place(address: string) {
  try {
    const url = new URL(address);
    return { site: url.host, path: url.pathname + url.search + url.hash };
  } catch {
    return { site: address, path: "" };
  }
}

const clock = (at: number) =>
  new Date(at).toLocaleTimeString(undefined, {
    hour: "numeric",
    minute: "2-digit",
  });

function Pane({
  browser,
  name,
  mark,
  active,
  onClose,
  both,
  pair,
}: {
  browser: AgentBrowser;
  name: string;
  mark: ReactNode;
  active: boolean;
  onClose: () => void;
} & Places) {
  const given = useContext(AgentBrowserClientContext);
  const visible = useVisible();
  const [pending, setPending] = useState<AgentBrowserControl | null>(null);
  const [failure, setFailure] = useState("");
  const [holder, setHolder] = useState(browser.holder);
  const [handedBack, setHandedBack] = useState(false);
  const [asText, setAsText] = useState(false);
  const [actual, setActual] = useState(false);
  const [drawn, setDrawn] = useState(false);
  const takeFocus = useRef(false);
  const keptFocus = useKeptFocus(active);
  const handBack = useRef<HTMLButtonElement>(null);
  const [queue] = useState(() =>
    createInputQueue(async (number, input) => {
      try {
        const client = await loadAgentBrowserClient(given);
        await client.input(browser.id, number, input);
      } catch (reason) {
        setFailure(String(reason));
      }
    }),
  );
  if (holder !== browser.holder) {
    setHolder(browser.holder);
    setHandedBack(holder === "person" && browser.holder === "agent");
  }
  if (handedBack && browser.doing) setHandedBack(false);

  const ended = typeof browser.stage === "object" ? browser.stage.ended : null;
  const waiting = browser.stage === "queued" || browser.stage === "opening";
  const open = browser.stage === "open";
  const lost = open && !browser.live;
  const person = open && browser.holder === "person";
  const returning = open && browser.returning;
  const paused = open && browser.holder === "nobody" && !returning;
  const acting = open && !lost && browser.holder === "agent";
  const state = ended
    ? "ended"
    : lost
      ? "lost"
      : person
        ? "control"
        : returning
          ? "returning"
          : paused
            ? "paused"
            : open
              ? "live"
              : (browser.stage as string);

  async function control(what: AgentBrowserControl) {
    setPending(what);
    setFailure("");
    try {
      const client = await loadAgentBrowserClient(given);
      await client.control(browser.id, what);
      return true;
    } catch (reason) {
      setFailure(String(reason));
      return false;
    } finally {
      setPending((current) => (current === what ? null : current));
    }
  }
  const press = (what: AgentBrowserControl) => ({
    busy: pending === what,
    onClick: () => void control(what),
  });

  const task = (
    <>
      <b>{name}</b> {browser.purpose}
    </>
  );
  const closes = browser.closes_at;
  let line: ReactNode = task;
  let spoken = `${name}, ${browser.purpose}`;
  if (person) {
    const unsaved = browser.read_only ? " Nothing can be saved here." : "";
    line = (
      <>
        <b>You have control.</b> {name} sees nothing.{unsaved}
      </>
    );
    spoken = browser.question
      ? `The page asks: ${browser.question.words}`
      : `You have control. ${name} sees nothing.${unsaved}`;
  } else if (returning) {
    line = (
      <>
        <b>Handed back.</b> {name} continues with its next message.
      </>
    );
    spoken = `Handed back. ${name} continues with its next message.`;
  } else if (paused && !lost) {
    spoken = `Paused. ${name} can’t act until you resume.`;
    line = (
      <>
        <CirclePause size={14} aria-hidden />
        {spoken}
        {closes !== null && ` Closes at ${clock(closes)}.`}
      </>
    );
  } else if (acting && handedBack) {
    line = (
      <>
        <b>Handed back.</b> {name} looks at the page again before it acts.
      </>
    );
    spoken = `Handed back. ${name} looks at the page again before it acts.`;
  } else if (acting && browser.doing) {
    line = (
      <>
        {task} · {browser.doing}…
      </>
    );
  }

  const checked = [browser.purpose, browser.build && `Build ${browser.build}`]
    .filter(Boolean)
    .join(" · ");
  let body: (Body & { action?: ReactNode }) | null = null;
  if (ended) {
    body = {
      ...endedBody(ended, name, checked),
      action: (
        <Button type="button" variant="outline" size="sm" onClick={onClose}>
          Close tab
        </Button>
      ),
    };
    spoken = body.title;
  } else if (browser.stage === "queued") {
    body = {
      icon: <Clock />,
      title: "Waiting for a free browser…",
      description: `Two are in use. ${name} starts when one is free.`,
    };
    spoken = body.title;
  } else if (browser.stage === "opening") {
    body = {
      icon: <Spinner size={16} />,
      title: "Opening a browser…",
      description: `${name} starts with an empty one. It isn’t signed in to anything of yours.`,
    };
    spoken = body.title;
  } else if (lost) {
    const trying =
      "ticketd keeps trying to reconnect. Stop closes the browser.";
    body = {
      icon: <TriangleAlert />,
      title: "Picture lost",
      description: paused ? `${name} is paused. ${trying}` : trying,
    };
    spoken = body.title;
  }

  const readable = acting || (paused && !lost);

  const { site, path } = place(browser.address);
  const label = `${name}’s browser`;
  return (
    <section
      {...keptFocus}
      className="browser-tab agent-browser"
      data-state={state}
      data-browser={browser.id}
      data-folded={pair?.folded ? "" : undefined}
      aria-label={label}
      tabIndex={-1}
      // The first click of a double click changes the buttons at once: the
      // second one would press whatever took the place under the pointer.
      onClickCapture={(event) => {
        if (event.detail > 1) event.stopPropagation();
      }}
    >
      <div className="ab-bar" role="toolbar" aria-label={label}>
        <Tooltip content={browser.address} overflowOnly>
          <span className="ab-site">
            <b>{site}</b>
            {!ended && <span>{path}</span>}
          </span>
        </Tooltip>
        {browser.build && (
          <span className="ab-build">Build {browser.build}</span>
        )}
        {both && (
          <IconButton
            type="button"
            size="icon-compact"
            label={both.label}
            aria-pressed={Boolean(pair)}
            onClick={both.run}
          >
            <Columns2 aria-hidden />
          </IconButton>
        )}
        {!ended && (
          <>
            {person ? (
              <Button
                ref={handBack}
                type="button"
                size="compact"
                {...press("give_back")}
              >
                Hand back
              </Button>
            ) : (
              !waiting &&
              !lost && (
                <>
                  {!returning && (
                    <Button
                      key={paused ? "resume" : "pause"}
                      type="button"
                      variant={paused ? "default" : "outline"}
                      size="compact"
                      {...press(paused ? "give_back" : "pause")}
                    >
                      {paused ? "Resume" : "Pause"}
                    </Button>
                  )}
                  <Button
                    type="button"
                    variant="outline"
                    size="compact"
                    busy={pending === "take_over"}
                    onClick={() => {
                      takeFocus.current = true;
                      // Nobody holds a page that they can't see.
                      if (pair?.folded) pair.toggle();
                      void control("take_over").then((done) => {
                        if (!done) takeFocus.current = false;
                      });
                    }}
                  >
                    Take over
                  </Button>
                </>
              )
            )}
            <Button
              type="button"
              variant="ghost-destructive"
              size="compact"
              data-stop=""
              {...press("stop")}
            >
              Stop
            </Button>
          </>
        )}
      </div>
      <div className="ab-who">
        {mark}
        {/* Two lines may not hold the whole task. */}
        <Tooltip content={person ? null : browser.purpose} overflowOnly>
          <p className="ab-line">{line}</p>
        </Tooltip>
        <span className="sr-only" role="status">
          {spoken}
        </span>
        {person && (
          <span className="ab-key">
            <Kbd>F6</Kbd> leaves the page
          </span>
        )}
        {acting && (
          <span className="ab-live">
            <i aria-hidden />
            Live
          </span>
        )}
        {readable && (
          <IconButton
            type="button"
            size="icon-compact"
            label="Page as text"
            aria-pressed={asText}
            onClick={() => setAsText(!asText)}
          >
            <FileText aria-hidden />
          </IconButton>
        )}
        {drawn && open && !lost && !pair?.folded && (
          <IconButton
            type="button"
            size="icon-compact"
            label="Actual size"
            aria-pressed={actual}
            onClick={() => setActual(!actual)}
          >
            <DesktopIcon name="ZoomIn" />
          </IconButton>
        )}
        {pair && (
          <IconButton
            type="button"
            size="icon-compact"
            label={pair.big ? "Show both" : "Enlarge"}
            onClick={pair.toggle}
          >
            {pair.big ? <Minimize2 aria-hidden /> : <Maximize2 aria-hidden />}
          </IconButton>
        )}
      </div>
      {pair && !pair.folded && pair.chat}
      {failure && !ended && (
        <Alert tone="error" size="compact">
          <AlertDescription>{failure}</AlertDescription>
        </Alert>
      )}
      {open && browser.question && (
        <div className="ab-notice" role="group" aria-label="The page asks">
          <p>The page asks: {browser.question.words}</p>
          {person && (
            <>
              <Button
                type="button"
                variant="outline"
                size="compact"
                {...press("no")}
              >
                Cancel
              </Button>
              <Button type="button" size="compact" {...press("yes")}>
                OK
              </Button>
            </>
          )}
        </div>
      )}
      <div
        className={body ? "browser-page blank" : "browser-page"}
        hidden={pair?.folded}
      >
        {!ended && !waiting && !pair?.folded && (
          <div
            className="ab-stage"
            hidden={Boolean(body)}
            // Scrolls only the view. It takes the focus so that keys can too.
            {...(actual && {
              role: "group",
              "aria-label": "Page at actual size",
              tabIndex: 0,
              "data-actual": "",
            })}
          >
            <Picture
              id={browser.id}
              watching={open && active && visible}
              live={browser.live}
              label={`Picture of ${browser.title || site}.${acting ? ` ${name} is using it.` : ""}`}
              actual={actual}
              onShown={setDrawn}
            >
              {person && active && !lost && (
                <PageInput
                  send={(input) => queue(browser.number, input)}
                  onLeave={() => handBack.current?.focus()}
                  takeFocusRef={takeFocus}
                />
              )}
            </Picture>
          </div>
        )}
        {body && !pair?.folded && (
          <EmptyState
            icon={body.icon}
            title={body.title}
            description={body.description}
            {...(body.action ? { action: body.action } : {})}
          />
        )}
      </div>
      {asText && readable && !pair?.folded && (
        <div className="ab-text" role="group" aria-label="Page as text">
          <dl>
            <dt>Page</dt>
            <dd>{browser.title || browser.address}</dd>
            {/* Whole here: the two lines above may cut them. */}
            <dt>Address</dt>
            <dd className="ab-whole">{browser.address}</dd>
            <dt>Task</dt>
            <dd className="ab-whole">{browser.purpose}</dd>
            <dt>State</dt>
            <dd>{paused ? spoken : "Live"}</dd>
            {acting && browser.doing && (
              <>
                <dt>Now</dt>
                <dd>{browser.doing}…</dd>
              </>
            )}
          </dl>
        </div>
      )}
    </section>
  );
}

export function AgentBrowserPane({
  browserId,
  agent,
  harness,
  active,
  onClose,
  both,
  pair,
}: Props) {
  const browsers = useAgentBrowsers();
  const found = browsers.find((one) => one.id === browserId);
  // The desktop keeps only the last few that ended; the tab keeps what it knew.
  const [last, setLast] = useState(found);
  if (found && found !== last) setLast(found);
  const browser: AgentBrowser | undefined =
    found ??
    (last && (isEnded(last) ? last : { ...last, stage: "open", live: false }));
  return (
    <BrowserActor agent={agent} harness={harness}>
      {({ name, mark }) =>
        browser ? (
          <Pane
            browser={browser}
            name={name}
            mark={mark}
            active={active}
            onClose={onClose}
            both={both}
            pair={pair}
          />
        ) : (
          <section
            className="browser-tab agent-browser"
            aria-label={`${name}’s browser`}
          >
            <div className="browser-page blank">
              <EmptyState {...endedBody("gone", name, "")} />
            </div>
          </section>
        )
      }
    </BrowserActor>
  );
}
