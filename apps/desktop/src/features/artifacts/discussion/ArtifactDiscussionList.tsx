/**
 * Every discussion of an Artifact, whatever version it is on: grouped by place, open and
 * resolved apart, with the question that waits for the person first in its place.
 */
import { useEffect, useRef, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { StatusDot } from "@/components/ui/status-dot";
import { AgentFace } from "@/features/agents/AgentFace";
import { useAgents } from "@/features/discussions/use-agents";
import { readReferences } from "@/features/discussions/references";
import type { Discussion } from "@/lib/api/discussions";
import { compactAgo } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { placeHeading, placesOf } from "./place-label";
import { placeOn, useMoves } from "../design/changes/pin-moves";

type Tab = "open" | "resolved";

export function ArtifactDiscussionList({
  items,
  versionId,
  asking,
  current,
  onOpen,
}: {
  items: Discussion[];
  /** The version on screen: a place on another says which. */
  versionId: string;
  /** Discussions whose Agent waits for the person. */
  asking: ReadonlySet<string>;
  /** The place its pin is on. */
  current?: string | undefined;
  onOpen: (id: string) => void;
}) {
  useMoves();
  const [tab, setTab] = useState<Tab>("open");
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
    </div>
  );
}

function Note({
  item,
  asks,
  onOpen,
}: {
  item: Discussion;
  asks: boolean;
  onOpen: (id: string) => void;
}) {
  const now = useNow();
  const agents = useAgents() ?? [];
  const first = item.first_entry;
  const name = first?.editing_agent ?? "You";
  const agent = agents.find((each) => each.name === first?.editing_agent);
  const replies = item.entry_count - 1;
  return (
    <li>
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
