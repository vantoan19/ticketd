import type { RecordOrigin } from "@/lib/api/provenance";

const channels = {
  command_line: "Ticketd CLI",
  desktop: "Ticketd desktop",
  automation: "Automation",
};

export function originActor(
  origin: RecordOrigin | null | undefined,
): string | null {
  return recordActorName(origin?.actor ?? null);
}

export function recordActorName(actor: string | null): string | null {
  switch (actor) {
    case "codex":
      return "Codex";
    case "claude-code":
      return "Claude Code";
    case "antigravity":
      return "Antigravity";
    default:
      return actor;
  }
}

/** An older record can identify its editor even if the original author is unknown. */
export function updateAuthor(update: {
  origin?: RecordOrigin | null | undefined;
  editing_agent: string | null;
  reported_at: string;
  updated_at: string;
}): string | null {
  return (
    originActor(update.origin) ??
    (update.updated_at === update.reported_at ? update.editing_agent : null)
  );
}

export function originLocation(origin: RecordOrigin | null | undefined) {
  return [origin?.device_label, origin?.checkout_label]
    .filter(Boolean)
    .join(" · ");
}

export function originContext(origin: RecordOrigin | null | undefined) {
  return [
    origin?.channel ? channels[origin.channel] : null,
    originLocation(origin),
  ]
    .filter(Boolean)
    .join(" · ");
}

export function actorAction(
  action: string,
  origin: RecordOrigin | null | undefined,
) {
  const actor = originActor(origin);
  if (actor) return `${action} by ${actor}`;
  const location = originLocation(origin);
  return location ? `${action} on ${location}` : null;
}

export function evidenceOriginParts(evidence: {
  origin?: RecordOrigin | null | undefined;
  editing_agent: string | null;
  created_at: string;
  updated_at: string;
}) {
  const { origin, editing_agent, created_at, updated_at } = evidence;
  return [
    origin?.source_label,
    actorAction("Added", origin) ??
      (editing_agent &&
        (created_at === updated_at
          ? `Added by ${editing_agent}`
          : `Last edited by ${editing_agent}`)),
  ];
}
