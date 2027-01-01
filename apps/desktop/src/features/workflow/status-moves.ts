import type { MappingGroup, StatusMoves } from "@/lib/api/workflow-contract";

export function selectedStatusMoves(
  groups: readonly MappingGroup[],
  moves: StatusMoves,
) {
  return Object.fromEntries(
    groups.map(({ key, suggested }) => [key, moves[key] ?? suggested.id]),
  );
}
