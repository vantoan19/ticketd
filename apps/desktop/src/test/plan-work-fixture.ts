import type { PlanWorkGroup } from "@/lib/api/plans";

type Blocker = {
  reference: string;
  status: string;
  title?: string;
  trashed?: boolean;
  unresolved?: boolean;
};

type Member = {
  reference: string;
  status: string;
  availability?: string | null;
  prerequisites?: readonly Blocker[];
  title?: string | undefined;
  trashed?: boolean;
};

function waitsOn(ticket: Member, members: readonly Member[]) {
  return (ticket.prerequisites ?? [])
    .filter((blocker) => blocker.unresolved !== false)
    .map((blocker) => ({
      title: blocker.reference,
      trashed: false,
      unresolved: true,
      ...blocker,
      inside_plan: members.some(
        (member) => member.reference === blocker.reference,
      ),
    }));
}

export function planWorkFixture(
  members: readonly Member[],
  wrapUp: string[] | null = null,
  overrides: Record<
    string,
    Partial<{
      unblocks: number;
      section_order: number;
      strip_order: number | null;
    }>
  > = {},
) {
  return {
    wrap_up: wrapUp,
    members: Object.fromEntries(
      members
        .filter((member) => !member.trashed)
        .map((member, index) => {
          let group: PlanWorkGroup = "Not counted";
          switch (member.status) {
            case "In review":
            case "In progress":
            case "Done":
              group = member.status;
              break;
            case "Todo":
              group =
                member.availability === "Ready" ||
                member.availability === "Blocked"
                  ? member.availability
                  : "Held by source";
              break;
          }
          return [
            member.reference,
            {
              group,
              unblocks: 0,
              section_order: index,
              strip_order: group === "Not counted" ? null : index,
              waits_on: waitsOn(member, members),
              ...overrides[member.reference],
            },
          ];
        }),
    ),
  };
}

export function planFlowFixture(
  members: readonly Member[],
  lanes: string[][],
  edges: { blocker: string; dependent: string }[] = [],
) {
  return {
    members: members.map((member) => ({
      ...member,
      title: member.title ?? member.reference,
      availability: member.availability ?? null,
    })),
    work: {
      lanes,
      edges,
      undrawn: edges.filter(
        ({ blocker, dependent }) =>
          lanes.findIndex((lane) => lane.includes(blocker)) >=
          lanes.findIndex((lane) => lane.includes(dependent)),
      ).length,
      tickets: Object.fromEntries(
        members.map((member) => [
          member.reference,
          {
            waits_on: waitsOn(member, members),
            blocks: edges
              .filter(({ blocker }) => blocker === member.reference)
              .map(({ dependent }) => dependent),
            cycle: false,
          },
        ]),
      ),
    },
    omitted: false,
  };
}
