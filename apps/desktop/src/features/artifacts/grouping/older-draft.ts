import type {
  ArtifactOlderChoice,
  ArtifactOlderGroup,
  ArtifactOlderStep,
} from "@/lib/api/artifact-organize";
import type { ArtifactType } from "@/lib/api/artifacts";

export interface OlderRow {
  step: ArtifactOlderStep;
  /** Set for an uncertain File, which stays out until the person adds it. */
  extra?: ArtifactOlderGroup["uncertain"][number]["proposal"];
  chosen: boolean;
}

/** What the person has made of one group. */
export interface OlderDraft {
  title: string;
  type: ArtifactType;
  rows: OlderRow[];
}

/**
 * What was reviewed. A group whose Files or links changed since is another one, so
 * nothing the person decided about the old one is confirmed for the new.
 */
export const reviewKey = (group: ArtifactOlderGroup) => JSON.stringify(group);

export const rowKey = (row: OlderRow) =>
  `${row.step.member.file_id} ${row.step.member.revision_id}`;

export function draftOf(group: ArtifactOlderGroup): OlderDraft {
  return {
    title: group.proposal.title,
    type: group.proposal.type,
    rows: [
      ...group.steps.map((step) => ({ step, chosen: true })),
      ...group.uncertain.flatMap(({ proposal, steps }) =>
        steps.map((step) => ({ step, extra: proposal, chosen: false })),
      ),
    ],
  };
}

export const chosenRows = (draft: OlderDraft) =>
  draft.rows.filter((row) => row.chosen);

/** A group needs two chosen Files to be worth grouping, and a title. */
export const ready = (draft: OlderDraft) =>
  chosenRows(draft).length > 1 && draft.title.trim() !== "";

/** "v2", "v3 · Current", or what happens to a File that is left out. */
export function versionLabel(draft: OlderDraft, row: OlderRow) {
  if (!row.chosen) return "Keep separate";
  const chosen = chosenRows(draft);
  const number = chosen.indexOf(row) + 1;
  return number === chosen.length ? `v${number} · Current` : `v${number}`;
}

const extension = (name: string) => /\.([^.]+)$/.exec(name)?.[1]?.toLowerCase();

/** The Files current would hold: the newest chosen one of every member. */
export function currentFiles(group: ArtifactOlderGroup, draft: OlderDraft) {
  const members = group.proposal.versions.at(-1)?.members ?? [];
  const held = new Map<string, string>();
  for (const { step, extra } of chosenRows(draft)) {
    // A File the person added continues the member of the same format.
    const continued =
      extra &&
      members.find(
        ({ name }) => extension(name) === extension(step.member.name),
      );
    held.set((continued ?? step.member).name, step.filename);
  }
  return [...held.values()];
}

export function moveRow(
  draft: OlderDraft,
  from: number,
  by: -1 | 1,
): OlderDraft {
  const to = from + by;
  const rows = [...draft.rows];
  const moved = rows[from];
  const other = rows[to];
  if (!moved || !other) return draft;
  rows[from] = other;
  rows[to] = moved;
  return { ...draft, rows };
}

export function choiceOf(
  group: ArtifactOlderGroup,
  draft: OlderDraft,
): ArtifactOlderChoice {
  const chosen = chosenRows(draft);
  return {
    proposal: group.proposal,
    title: draft.title.trim(),
    artifact_type: draft.type,
    steps: chosen.map((row) => row.step),
    added: [...new Set(chosen.flatMap((row) => row.extra ?? []))],
  };
}
