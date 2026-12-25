import { expect, test } from "vitest";
import type {
  ArtifactFile,
  ArtifactVersionSummary,
  ArtifactView,
} from "@/lib/api/artifacts";
import { artifactView } from "../organize/test-fixtures";
import { comparedFile, comparisonStart } from "./compare-model";

const file = (name: string, primary = false): ArtifactFile => ({
  name,
  role: primary ? "primary" : "image",
  primary,
  file_id: name,
  filename: name,
  size_bytes: 1,
  locator: `attachments/${name}`,
  target: `${name}~r`,
  missing: null,
});

const version = (number: number, removed = false): ArtifactVersionSummary => ({
  id: `v${number}`,
  number,
  current: false,
  saved_at: "2026-12-25T09:00:00Z",
  saved_by: null,
  device: null,
  note: null,
  restored_from: null,
  approvals: [],
  removed,
  contender: false,
  shared_base: false,
  draft_base: null,
  passed_over: [],
});

const view = (number: number, files: ArtifactFile[]): ArtifactView => ({
  ...artifactView,
  version_id: `v${number}`,
  number,
  files,
});

const print = file("coast.png", true);

test.each([
  ["the version before the one read", 3, [1, 2, 3], ["v2", "v3"]],
  ["a newer one beside the oldest", 1, [1, 2, 3], ["v1", "v2"]],
])("starts with %s, older on the left", (_, read, numbers, sides) => {
  const start = comparisonStart(
    view(read, [print]),
    print,
    numbers.map((number) => version(number)),
  );
  expect(start?.map((side) => side.version)).toEqual(sides);
});

test("passes over a removed version", () => {
  const start = comparisonStart(view(3, [print]), print, [
    version(1),
    version(2, true),
    version(3),
  ]);
  expect(start?.[0].version).toBe("v1");
});

test("sets two pictures of one version side by side", () => {
  const start = comparisonStart(
    view(1, [print, file("evening.png"), file("notes.pdf")]),
    print,
    [version(1)],
  );
  expect(start?.map((side) => side.name)).toEqual(["evening.png", "coast.png"]);
});

test.each([
  ["a File with nothing to stand beside", [print]],
  ["a picture beside only a PDF", [print, file("notes.pdf")]],
  ["a video", [file("card.mp4", true), file("retry.mp4")]],
])("offers no comparison for %s", (_, files) => {
  expect(comparisonStart(view(1, files), files[0], [version(1)])).toBeNull();
});

test("never compares a Design as a whole, only a File inside it", () => {
  const design: ArtifactView = {
    ...view(2, [file("index.html", true), print]),
    artifact_type: "design",
  };
  expect(comparedFile(design, undefined)).toBeUndefined();
  expect(comparedFile(design, print)).toBe(print);
});
