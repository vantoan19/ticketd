import type {
  ArtifactOlderFiles,
  ArtifactOlderGroup,
  ArtifactOlderStep,
} from "@/lib/api/artifact-organize";

const step = (filename: string): ArtifactOlderStep => ({
  filename,
  member: {
    name: filename,
    role: "file",
    file_id: filename,
    revision_id: `${filename}-r`,
  },
});

const proposal = (id: string, title: string, steps: ArtifactOlderStep[]) => ({
  id,
  title,
  type: "file" as const,
  primary: steps.at(-1)?.filename ?? "",
  reason: "similar names on the same owner",
  owner: { kind: "ticket", id: "ticket-1", label: "T-CK42 Checkout" },
  inputs: steps.map((each) => ({
    file_id: each.member.file_id,
    snapshot: "snapshot",
  })),
  versions: steps.map((each) => ({
    saved_at: null,
    members: [each.member],
  })),
});

export function olderGroup(): ArtifactOlderGroup {
  const steps = [step("checkout-v1.html"), step("checkout-v2.html")];
  const extra = [step("receipt.html")];
  return {
    proposal: proposal("group-1", "Checkout study", steps),
    steps,
    uncertain: [
      { proposal: proposal("extra-1", "Receipt", extra), steps: extra },
    ],
  };
}

export const olderFiles = (): ArtifactOlderFiles => ({
  groups: [olderGroup()],
  groupings: [],
});
