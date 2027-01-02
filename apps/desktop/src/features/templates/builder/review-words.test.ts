import { expect, test } from "vitest";
import { changesBetween, valueAt, type Json } from "./merge";
import { lines } from "./review-words";

const step = (who: Json) => ({
  workflows: [{ name: "Bug Fixing", steps: [{ name: "Fixing", who }] }],
});
const folio = { agent: "Folio", starts: "automatic", access: "check" };

const said = (was: Json, now: Json) =>
  changesBetween(was, now).flatMap((change) =>
    lines(change, valueAt(was, change.path), valueAt(now, change.path)),
  );

test("who does a step is said as a sentence", () => {
  expect(said(step(folio), step("you"))).toEqual([
    {
      kind: "value",
      before: "Folio, starts by itself, runs checks",
      after: "You",
    },
  ]);
});

test("what the Agent of a step is told is shown as writing", () => {
  expect(
    said(
      step({ ...folio, says: "Fix it." }),
      step({ ...folio, says: "Fix it. Stop before you push." }),
    ),
  ).toEqual([
    {
      kind: "text",
      before: "Fix it.",
      after: "Fix it. Stop before you push.",
    },
  ]);
});
