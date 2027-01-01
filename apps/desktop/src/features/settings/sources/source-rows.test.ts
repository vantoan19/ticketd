import { expect, test } from "vitest";
import { beaconSource } from "@/test/source-fixtures";
import type { SourceEntry } from "@/lib/api/sources";
import { sourceItems, sourceName, sourceRows } from "./source-rows";

const named = (item_name: { one: string; many: string } | null) =>
  ({
    ...beaconSource,
    source: {
      ...beaconSource.source,
      presentation: { ...beaconSource.source.presentation!, item_name },
    },
  }) satisfies SourceEntry;

test("a source without names for its items says issues", () => {
  expect(sourceItems(beaconSource.source)).toEqual({
    one: "issue",
    many: "issues",
  });
  expect(sourceItems(named(null).source)).toEqual({
    one: "issue",
    many: "issues",
  });
  expect(sourceName(beaconSource)).toBe("Beacon Tracker");
});

test("a source that names its items is called by them until the connection is renamed", () => {
  const items = { one: "beacon", many: "beacons" };
  const entry = named(items);
  expect(sourceItems(entry.source)).toEqual(items);
  expect(sourceName({ ...entry, saved: null })).toBe("Beacons");
  const saved = { ...beaconSource.saved!, id: "b1", name: "Beacon Tracker" };
  expect(sourceName({ ...entry, saved })).toBe("Beacons");
  expect(
    sourceName({ ...entry, saved: { ...saved, name: "Our beacons" } }),
  ).toBe("Our beacons");
  const [row] = sourceRows([{ ...entry, saved }], [], null);
  expect(row?.name).toBe("Beacons");
});

test("only the first letter of an item name is capitalised", () => {
  const entry = named({ one: "NFC tag", many: "NFC tags" });
  expect(sourceName({ ...entry, saved: null })).toBe("NFC tags");
});
