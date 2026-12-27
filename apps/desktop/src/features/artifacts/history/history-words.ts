import type {
  ArtifactVersionCleanup,
  ArtifactVersionSummary,
} from "@/lib/api/artifacts";
import { compactAgo, dayLabel, startOfLocalDay } from "@/lib/format";

/** More versions than this are grouped by day and can be filtered. */
export const MANY_VERSIONS = 10;

const DAY = 86_400_000;

export const authorName = (by: string | null) => by ?? "You";

/** "Ari’s", or "your" for the person. */
export const possessive = (by: string | null) => (by ? `${by}’s` : "your");

const month = (timestamp: string, style: "long" | "short") =>
  new Date(timestamp).toLocaleDateString("en-US", {
    month: style,
    day: "numeric",
  });

/** "Just now", "4m ago", "2d ago", then the date: "Dec 18". */
export function savedAgo(timestamp: string, now: number): string {
  const age = compactAgo(timestamp, now);
  if (age === null) return timestamp;
  if (age === "now") return "Just now";
  return now - new Date(timestamp).getTime() < 4 * DAY
    ? `${age} ago`
    : month(timestamp, "short");
}

/**
 * The version's number, and what tells it apart when offline saves share it:
 * the author, and the computer as well when one author saved both.
 */
export function tellApart(
  version: ArtifactVersionSummary,
  versions: ArtifactVersionSummary[],
): string | null {
  const twins = versions.filter(
    (other) =>
      other.number === version.number &&
      other.id !== version.id &&
      other.draft_base === null,
  );
  if (version.draft_base !== null || twins.length === 0) return null;
  const author = authorName(version.saved_by);
  return version.device &&
    twins.some((other) => other.saved_by === version.saved_by)
    ? `${author} · ${version.device}`
    : author;
}

/** A version, or anything else the history lists at its time. */
export interface Saved {
  saved_at: string;
}

export interface VersionGroup<Item extends Saved = ArtifactVersionSummary> {
  label: string;
  versions: Item[];
}

/** "December 14 – 20", across months "November 30 – December 4". */
function range(newest: string, oldest: string): string {
  const from = month(oldest, "long");
  const to = month(newest, "long");
  if (from === to) return to;
  return from.split(" ")[0] === to.split(" ")[0]
    ? `${from} – ${to.split(" ")[1]}`
    : `${from} – ${to}`;
}

/**
 * Newest first, the two most recent days each as a group, and everything older
 * as one group to fold away.
 */
export function byDay<Item extends Saved>(
  versions: Item[],
  now: number,
): { recent: VersionGroup<Item>[]; older: VersionGroup<Item> | null } {
  const days: Item[][] = [];
  let day = Number.NaN;
  for (const version of versions) {
    const its = startOfLocalDay(new Date(version.saved_at));
    if (its !== day) days.push([]);
    day = its;
    days[days.length - 1]!.push(version);
  }
  const recent = days.slice(0, 2).map((group) => {
    const at = group[0]!.saved_at;
    const label = dayLabel(at, now, "en-US");
    return {
      label:
        label === "Today" || label === "Yesterday" ? label : month(at, "long"),
      versions: group,
    };
  });
  const rest = days.slice(2).flat();
  return {
    recent,
    older: rest.length
      ? {
          label: range(rest[0]!.saved_at, rest[rest.length - 1]!.saved_at),
          versions: rest,
        }
      : null,
  };
}

/** Whose approval the history ends on, and that it covers one version only. */
export function approvalNote(
  versions: ArtifactVersionSummary[],
  shownId: string,
  now: number,
): string | null {
  const approved = versions.filter((version) => version.approvals.length > 0);
  if (approved.length === 0) return null;
  const last = (version: ArtifactVersionSummary) =>
    version.approvals[version.approvals.length - 1]!;
  const shown = approved.find((version) => version.id === shownId);
  const version =
    shown ??
    approved.reduce((latest, each) =>
      last(each).at > last(latest).at ? each : latest,
    );
  const { by, at } = last(version);
  const when =
    now - new Date(at).getTime() < 60_000
      ? "just now"
      : `on ${month(at, "short")}`;
  const said = `${authorName(by)} approved v${version.number} ${when}.`;
  return shown ? said : `${said} Each version has its own approval.`;
}

/** Why a version stays, in the words of the history. */
export function protectedBecause(version: ArtifactVersionCleanup): string {
  const words = version.reasons.map(({ code, message }) => {
    if (code === "current") return "Current version";
    if (code === "accepted") return "Approved";
    if (code === "discussed") return "Has a discussion";
    if (code === "pinned") return message.replace(/^is pinned/, "Pinned");
    if (code === "contender" || code === "shared_base")
      return "Waiting for a choice";
    if (code === "draft") return "Linked from a draft on this computer";
    return "Already removed";
  });
  return [...new Set(words)].join(" · ");
}
