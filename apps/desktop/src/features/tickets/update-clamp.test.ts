import { expect, test } from "vitest";
import { updateClampLines } from "./update-clamp";

const link = "[run.log](ticketd://attachment/workspace/a1)";
const picture = "![Dashboard](ticketd://attachment/workspace/p1)";

test("plain text clamps at four lines by default and preserves explicit overrides", () => {
  expect(updateClampLines("Partial captures now refund the amount.")).toBe(4);
  expect(updateClampLines("Partial captures now refund the amount.", 8)).toBe(
    8,
  );
});

test("a lone attachment link, which is a card, clamps at forty", () => {
  expect(updateClampLines(`See\n\n${link}\n`)).toBe(40);
  expect(updateClampLines(`See ${link} for details`)).toBe(4);
});

test("a picture adds its own 240px of height to the allowance", () => {
  expect(updateClampLines(`Before the fix:\n\n${picture}\n`)).toBe(18);
  expect(updateClampLines(`${picture}\n\n${picture}`)).toBe(32);
});

test("a picture and a card row add up", () => {
  expect(updateClampLines(`${picture}\n\n${link}`)).toBe(54);
});
