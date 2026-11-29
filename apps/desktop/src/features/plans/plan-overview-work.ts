import type { PlanWorkGroup, PlanWorkMember, View } from "@/lib/api/plans";

type Item = Omit<PlanWorkMember, "waits_on"> & {
  ticket: View["members"][number];
  waitsOn: (PlanWorkMember["waits_on"][number] & { insidePlan: boolean })[];
};

const sectionGroups = {
  inReview: "In review",
  inProgress: "In progress",
  ready: "Ready",
  blocked: "Blocked",
  held: "Held by source",
  done: "Done",
  notCounted: "Not counted",
} as const satisfies Record<string, PlanWorkGroup>;

/** Join the core's projection to the members already loaded for the Overview. */
export function overviewWork(view: View) {
  const items = view.members.flatMap<Item>((ticket) => {
    const member = view.work?.members[ticket.reference];
    if (!member) return [];
    return [
      {
        ...member,
        ticket,
        waitsOn: member.waits_on.map((blocker) => ({
          ...blocker,
          insidePlan: blocker.inside_plan,
        })),
      },
    ];
  });
  const section = (group: PlanWorkGroup) =>
    items
      .filter((item) => item.group === group)
      .sort((a, b) => a.section_order - b.section_order);
  const strip = items
    .filter(
      (
        item,
      ): item is Item & {
        strip_order: number;
        group: Exclude<PlanWorkGroup, "Not counted">;
      } => item.strip_order !== null && item.group !== "Not counted",
    )
    .sort((a, b) => a.strip_order - b.strip_order);
  return {
    sections: {
      inReview: section(sectionGroups.inReview),
      inProgress: section(sectionGroups.inProgress),
      ready: section(sectionGroups.ready),
      blocked: section(sectionGroups.blocked),
      held: section(sectionGroups.held),
      done: section(sectionGroups.done),
      notCounted: section(sectionGroups.notCounted),
    },
    strip,
  };
}

export type PlanOverviewWork = ReturnType<typeof overviewWork>;
