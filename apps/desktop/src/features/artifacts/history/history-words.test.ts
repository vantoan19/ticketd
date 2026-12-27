import { describe, expect, it } from "vitest";
import type { ArtifactVersionSummary } from "@/lib/api/artifacts";
import { approvalNote, byDay, savedAgo, tellApart } from "./history-words";

const NOW = new Date(2026, 11, 25, 12).getTime();
const at = (day: number, hour = 10) =>
  new Date(2026, 11, day, hour).toISOString();

function version(
  id: string,
  number: number,
  extra: Partial<ArtifactVersionSummary> = {},
): ArtifactVersionSummary {
  return {
    id,
    number,
    current: false,
    saved_at: at(25),
    saved_by: "Designer",
    device: null,
    note: null,
    restored_from: null,
    approvals: [],
    removed: false,
    contender: false,
    shared_base: false,
    draft_base: null,
    passed_over: [],
    ...extra,
  };
}

describe("savedAgo", () => {
  it("reads as an age for four days and as a date after", () => {
    expect(savedAgo(at(24), NOW)).toBe("1d ago");
    expect(savedAgo(at(18), NOW)).toBe("Dec 18");
  });
});

describe("tellApart", () => {
  it("names the author when two versions share a number", () => {
    const versions = [
      version("a", 3),
      version("b", 3, { saved_by: "Ari" }),
      version("c", 2),
    ];
    expect(tellApart(versions[1]!, versions)).toBe("Ari");
    expect(tellApart(versions[2]!, versions)).toBeNull();
  });

  it("adds the computer when one author saved both", () => {
    const versions = [
      version("a", 3, { device: "MacBook" }),
      version("b", 3, { device: "Studio Mac" }),
    ];
    expect(tellApart(versions[0]!, versions)).toBe("Designer · MacBook");
  });
});

describe("byDay", () => {
  it("keeps the two newest days open and folds the rest under their range", () => {
    const { recent, older } = byDay(
      [
        version("e", 5),
        version("d", 4, { saved_at: at(24) }),
        version("c", 3, { saved_at: at(20) }),
        version("b", 2, { saved_at: at(14) }),
      ],
      NOW,
    );
    expect(recent.map((group) => group.label)).toEqual(["Today", "Yesterday"]);
    expect(older?.label).toBe("December 14 – 20");
    expect(older?.versions).toHaveLength(2);
  });
});

describe("approvalNote", () => {
  const versions = [
    version("c", 3),
    version("b", 2, { approvals: [{ by: null, at: at(18) }] }),
  ];

  it("says each version has its own approval beside an unapproved one", () => {
    expect(approvalNote(versions, "c", NOW)).toBe(
      "You approved v2 on Dec 18. Each version has its own approval.",
    );
    expect(approvalNote(versions, "b", NOW)).toBe("You approved v2 on Dec 18.");
  });
});
