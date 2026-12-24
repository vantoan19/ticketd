import { expect, test } from "vitest";
import { matchingPassage } from "./matching-passage";

test("a match far in starts near it, and a near one keeps the text's start", () => {
  const far = `${"a".repeat(60)} the receipt when the bank confirms payment.`;
  expect(matchingPassage(far, "payment")).toBe(
    "…receipt when the bank confirms payment.",
  );
  expect(matchingPassage("Offer another payment method", "payment")).toBe(
    "Offer another payment method",
  );
  expect(matchingPassage("Nothing here", "payment")).toBe("");
});
