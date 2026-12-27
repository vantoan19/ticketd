import { expect, test } from "vitest";
import { recordTabSchema } from "@/features/tabs/tab-targets";
import { pinned } from "./pinned-tab";

const stored = {
  kind: "record",
  recordKind: "artifact",
  id: "art-1",
  version: "v1",
  title: "Checkout flow",
} as const;

test("a kept Artifact tab comes back on its version", () => {
  expect(recordTabSchema.parse(JSON.parse(JSON.stringify(stored)))).toEqual(
    stored,
  );
});

test("a ticket tab stored before versions still loads", () => {
  const old = { kind: "record", recordKind: "ticket", id: "T-1", title: "T-1" };
  expect(recordTabSchema.parse(old)).toEqual(old);
});

test("choosing current lets the tab follow it", () => {
  const tab = { ...stored, key: "k", preview: false };
  expect(pinned(null)(tab)).toEqual({ ...tab, version: undefined });
});
