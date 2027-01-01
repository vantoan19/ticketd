/**
 * The versions as a time line, in the place of the field: what changed, who made
 * it and when, what can be done with it, and the line to drag along.
 */
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
} from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { AgentFace } from "@/features/agents/AgentFace";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useNow } from "@/lib/use-now";
import { savedAgo } from "../../history/history-words";
import { useHarnessNamed } from "../changes/use-harness-named";
import { useAgentNamed } from "../comments/use-agent-named";
import type { DesignVersion } from "./use-versions";
import "./timeline.css";

function Maker({ version }: { version: DesignVersion }) {
  const harness = useHarnessNamed(version.by);
  const agent = useAgentNamed(version.by);
  if (agent) return <AgentFace agent={agent} size={18} />;
  if (harness)
    return (
      <HarnessMark
        harness={harness.id}
        markId={harness.mark_id}
        name={harness.name}
        decorative
      />
    );
  return (
    <span
      className="design-time-initial"
      data-person={!version.by || undefined}
      aria-hidden="true"
    >
      {version.maker.slice(0, 1)}
    </span>
  );
}

const lower = (words: string) => (words === "Just now" ? "just now" : words);

export function TimeLine({
  versions,
  shownId,
  currentNumber,
  onShow,
  onClose,
  actions,
  autoFocus,
}: {
  versions: DesignVersion[];
  shownId: string;
  currentNumber: number;
  onShow: (version: DesignVersion) => void;
  onClose: () => void;
  /** What can be done with the shown version. */
  actions?: (shown: DesignVersion) => ReactNode;
  autoFocus: boolean;
}) {
  const now = useNow();
  // The line follows the hand at once; the canvas may still be reading.
  const [picked, setPicked] = useState<{ from: string; id: string }>();
  // A pick is over once the canvas moved, or coming back would revive it.
  if (picked && picked.from !== shownId) setPicked(undefined);
  const id = picked?.from === shownId ? picked.id : shownId;
  const index = Math.max(
    0,
    versions.findIndex((each) => each.id === id),
  );
  const shown = versions[index];
  const track = useRef<HTMLDivElement>(null);
  const current = useRef<HTMLButtonElement>(null);
  const dragging = useRef<AbortController>(null);

  useEffect(() => () => dragging.current?.abort(), []);
  const [focus] = useState(autoFocus);
  useEffect(() => {
    if (focus) track.current?.focus({ preventScroll: true });
  }, [focus]);
  // Among many versions the shown one stays in sight.
  useLayoutEffect(() => {
    current.current?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [shown?.id]);

  // What was picked last, also before it has been drawn.
  const wanted = useRef(shownId);
  useEffect(() => {
    wanted.current = shownId;
  }, [shownId]);
  const show = (version: DesignVersion | undefined) => {
    if (!version || version.id === wanted.current) return;
    wanted.current = version.id;
    setPicked({ from: shownId, id: version.id });
    onShow(version);
  };
  const nearest = (x: number) => {
    const buttons = [...(track.current?.querySelectorAll("button") ?? [])];
    const away = (button: Element) => {
      const box = button.getBoundingClientRect();
      return Math.abs(box.left + box.width / 2 - x);
    };
    let best = 0;
    buttons.forEach((button, at) => {
      if (away(button) < away(buttons[best]!)) best = at;
    });
    show(versions[best]);
  };
  const onPointerDown = (event: PointerEvent) => {
    if (event.button !== 0) return;
    event.preventDefault();
    track.current?.focus({ preventScroll: true });
    nearest(event.clientX);
    dragging.current?.abort();
    const drag = new AbortController();
    dragging.current = drag;
    const { signal } = drag;
    const over = () => drag.abort();
    window.addEventListener(
      "pointermove",
      (move) => latest.current(move.clientX),
      { signal },
    );
    window.addEventListener("pointerup", over, { signal });
    window.addEventListener("pointercancel", over, { signal });
  };
  const latest = useRef(nearest);
  useLayoutEffect(() => {
    latest.current = nearest;
  });
  const onKeyDown = (event: KeyboardEvent) => {
    const at = versions.findIndex((each) => each.id === wanted.current);
    const to = {
      ArrowLeft: at - 1,
      ArrowDown: at - 1,
      ArrowRight: at + 1,
      ArrowUp: at + 1,
      Home: 0,
      End: versions.length - 1,
    }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    event.stopPropagation();
    show(versions[to]);
  };

  if (!shown) return null;
  const old = !shown.current && !shown.contender;
  const words = shown.released
    ? "Removed by cleanup"
    : (shown.note ?? shown.label);
  return (
    <div
      className="design-time"
      role="group"
      aria-label="Versions"
      data-float=""
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.defaultPrevented) return;
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }}
    >
      <div className="design-time-line">
        <Tooltip content={words} overflowOnly>
          <p>{words}</p>
        </Tooltip>
        <span className="design-time-when">
          {shown.maker}, {lower(savedAgo(shown.savedAt, now))}
        </span>
        <span className="design-time-actions">
          {actions?.(shown)}
          <IconButton
            label={
              old ? `Back to v${currentNumber} (Esc)` : "Close versions (Esc)"
            }
            size="icon-compact"
            onClick={onClose}
          >
            <DesktopIcon name="X" />
          </IconButton>
        </span>
      </div>
      <div
        ref={track}
        className="design-time-track"
        role="slider"
        tabIndex={0}
        aria-label="Version"
        aria-valuemin={1}
        aria-valuemax={versions.length}
        aria-valuenow={index + 1}
        aria-valuetext={`Version ${shown.number}, ${shown.note ?? "no description"}, ${shown.maker}`}
        onPointerDown={onPointerDown}
        onKeyDown={onKeyDown}
      >
        <div>
          {versions.map((each, at) => (
            <span key={each.id} className="design-time-step">
              {at > 0 && <i data-past={at <= index || undefined} />}
              <button
                ref={each.id === shown.id ? current : undefined}
                type="button"
                tabIndex={-1}
                aria-current={each.id === shown.id || undefined}
                aria-label={`Version ${each.number}${each.note ? `, ${each.note}` : ""}${each.approved ? ", approved" : ""}${each.released ? ", removed by cleanup" : ""}`}
                data-released={each.released || undefined}
              >
                <Maker version={each} />
                {each.label}
                {each.approved && <DesktopIcon name="Check" size={12} />}
              </button>
            </span>
          ))}
        </div>
      </div>
      {/* Said, so that nobody has to read the line to know where they are. */}
      <span className="sr-only" role="status">
        {old
          ? `You are looking at ${shown.label}. Press Escape to go back to v${currentNumber}.`
          : ""}
      </span>
    </div>
  );
}
