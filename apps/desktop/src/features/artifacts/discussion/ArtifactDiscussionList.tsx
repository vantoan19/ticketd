/**
 * Every discussion of an Artifact, whatever version it is on: grouped by place, open and
 * resolved apart, with the question that waits for the person first in its place.
 */
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { StatusDot } from "@/components/ui/status-dot";
import { AgentFace } from "@/features/agents/AgentFace";
import { useAgents } from "@/features/discussions/use-agents";
import { readReferences } from "@/features/discussions/references";
import type { Discussion } from "@/lib/api/discussions";
import { compactAgo } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import type { CommentState } from "./design-states";
import { placeHeading, placesOf } from "./place-label";
import { placeOn, useMoves } from "../design/changes/pin-moves";

type Tab = "open" | "resolved";

export function ArtifactDiscussionList({
  items,
  versionId,
  asking,
  current,
  onOpen,
  send,
}: {
  items: Discussion[];
  /** The version on screen: a place on another says which. */
  versionId: string;
  /** Discussions whose Agent waits for the person. */
  asking: ReadonlySet<string>;
  /** The place its pin is on. */
  current?: string | undefined;
  onOpen: (id: string) => void;
  /** A Design only: choosing open comments to send together, and how each stands. */
  send?:
    | {
        states: ReadonlyMap<string, CommentState>;
        onSend: (chosen: Discussion[]) => void;
      }
    | undefined;
}) {
  useMoves();
  const [tab, setTab] = useState<Tab>("open");
  // Kept as what the person changed, so a new comment is chosen like the rest.
  const [changed, setChanged] = useState<ReadonlySet<string>>(new Set());
  // Ticked by itself is only what still waits for an answer.
  const ticked = (id: string) =>
    changed.has(id) === !!send?.states.get(id)?.answered;
  const free = send
    ? items.filter(
        (item) => !item.resolved_at && !send.states.get(item.id)?.busy,
      )
    : [];
  const chosen = free.filter((item) => ticked(item.id));
  const toggle = (id: string) =>
    setChanged((current) => {
      const next = new Set(current);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const places = placesOf(items);
  const open = items.filter((item) => !item.resolved_at).length;
  // Once for each place a pin leads to; a later refresh leaves the scroll alone.
  const pinnedPlace = useRef<HTMLElement>(null);
  useEffect(() => {
    pinnedPlace.current?.scrollIntoView?.({ block: "nearest" });
  }, [current]);
  return (
    <div className="artifact-notes">
      <SegmentedControl
        aria-label="Discussions shown"
        value={tab}
        onValueChange={setTab}
        options={[
          { value: "open", label: "Open", count: open },
          {
            value: "resolved",
            label: "Resolved",
            count: items.length - open,
          },
        ]}
      />
      {places.map((place) => {
        const shown = tab === "open" ? place.open : place.resolved;
        if (!shown.length) return null;
        const pinned = place.first.file?.pinned.artifact;
        const number = place.first.file?.version_number;
        const heading = placeHeading(place.first);
        // One whose part was found on this version stands here, not there.
        const elsewhere =
          pinned &&
          pinned.version_id !== versionId &&
          !placeOn(versionId, place.first.id);
        return (
          <section
            key={place.key}
            className="artifact-place"
            aria-label={heading}
            data-current={place.key === current || undefined}
            ref={place.key === current ? pinnedPlace : undefined}
          >
            <h3>
              <span className="artifact-pin-number">{place.number}</span>
              <span className="truncate">{heading}</span>
              {elsewhere && number && (
                <span className="discussion-muted">On v{number}</span>
              )}
              <span className="discussion-muted">{shown.length}</span>
            </h3>
            <ul>
              {[...shown]
                .sort(
                  (a, b) => Number(asking.has(b.id)) - Number(asking.has(a.id)),
                )
                .map((item) => (
                  <Note
                    key={item.id}
                    item={item}
                    asks={asking.has(item.id)}
                    onOpen={onOpen}
                    state={send?.states.get(item.id)?.words ?? null}
                    choose={
                      free.includes(item)
                        ? {
                            chosen: ticked(item.id),
                            toggle: () => toggle(item.id),
                          }
                        : undefined
                    }
                  />
                ))}
            </ul>
            {tab === "open" && place.resolved.length > 0 && (
              <button
                type="button"
                className="artifact-resolved-here"
                onClick={() => setTab("resolved")}
              >
                <DesktopIcon name="CircleCheck" size={14} />
                {place.resolved.length} resolved here
              </button>
            )}
          </section>
        );
      })}
      {send && tab === "open" && free.length > 0 && (
        <div className="artifact-send-bar">
          <Button
            type="button"
            size="control"
            disabled={chosen.length === 0}
            onClick={() => send.onSend(chosen)}
          >
            <DesktopIcon name="Send" size={13} />
            Send {chosen.length}
          </Button>
        </div>
      )}
    </div>
  );
}

function Note({
  item,
  asks,
  onOpen,
  state,
  choose,
}: {
  item: Discussion;
  asks: boolean;
  onOpen: (id: string) => void;
  /** How it stands with the request that carries it. */
  state: string | null;
  choose?: { chosen: boolean; toggle: () => void } | undefined;
}) {
  const now = useNow();
  const agents = useAgents() ?? [];
  const first = item.first_entry;
  const name = first?.editing_agent ?? "You";
  const agent = agents.find((each) => each.name === first?.editing_agent);
  const replies = item.entry_count - 1;
  return (
    <li className={choose && "artifact-note-row"}>
      {choose && (
        <input
          type="checkbox"
          aria-label={`Send: ${first ? readReferences(first.body).words : "comment"}`}
          checked={choose.chosen}
          onChange={choose.toggle}
        />
      )}
      <button
        type="button"
        className="artifact-note"
        onClick={() => onOpen(item.id)}
      >
        {agent ? (
          <AgentFace agent={agent} size={20} />
        ) : (
          <span
            className="artifact-initial"
            data-person={!first?.editing_agent || undefined}
            aria-hidden="true"
          >
            {first?.editing_agent ? (
              name.charAt(0).toUpperCase()
            ) : (
              <DesktopIcon name="UserRound" size={16} />
            )}
          </span>
        )}
        <span className="artifact-note-words">
          <span className="artifact-note-by">
            <strong>{name}</strong>
            {asks && (
              <span className="artifact-asks">
                <StatusDot tone="attention" />
                Asks you
              </span>
            )}
            <time dateTime={item.updated_at}>
              {compactAgo(item.updated_at, now)}
            </time>
          </span>
          <span className="artifact-note-body">
            {first && readReferences(first.body).words}
          </span>
          {state && <span className="discussion-muted">{state}</span>}
          {replies > 0 && (
            <span className="discussion-muted">
              {replies} {replies === 1 ? "reply" : "replies"}
            </span>
          )}
        </span>
      </button>
    </li>
  );
}
