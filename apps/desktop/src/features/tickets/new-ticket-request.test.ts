import { expect, it } from "vitest";
import { quotedPassage } from "./new-ticket-request";

const now = Date.parse("2026-12-06T12:00:00Z");
const at = "2026-12-05T20:00:00Z";
const link = "[T-KQ12](ticketd://ticket/T-KQ12)";

it("names where a quoted passage came from", () => {
  expect(quotedPassage("Lock it.", link, null, now)).toBe(
    `> Lock it.\n\nFrom ${link}\n`,
  );
  expect(quotedPassage("Lock it.", null, null, now)).toBe("> Lock it.\n");
});

it("credits an agent's update and leaves the person's own unnamed, never 'You'", () => {
  expect(quotedPassage("Lock it.", link, { author: "codex", at }, now)).toMatch(
    /^> Lock it\.\n\nFrom \[T-KQ12\]\S+ · Update by codex, .+\n$/,
  );
  const own = quotedPassage("Lock it.", link, { author: "", at }, now);
  expect(own).toMatch(/· Update, .+\n$/);
  expect(own).not.toContain("You");
  expect(own).not.toContain(" by ");
});
