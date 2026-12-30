import { readFileSync } from "node:fs";
import { expect, test } from "vitest";

const source = readFileSync(
  new URL("./SplitTicketWorkspace.tsx", import.meta.url),
  "utf8",
);

test("the navigator layout ignores earlier saved widths and keeps Inbox, Plan, Flow and board sizes separate", () => {
  expect(source).toMatch(/id: "ticketd\.workspace\.v3"/);
  expect(source).toMatch(/id: "ticketd\.workspace\.inbox\.v1"/);
  expect(source).toMatch(/id: "ticketd\.workspace\.board\.v1"/);
  expect(source).toMatch(/id: "ticketd\.workspace\.plan\.v1"/);
  expect(source).toMatch(/id: "ticketd\.workspace\.flow\.v1"/);
  expect(source).toMatch(
    /LIST_WIDTH = \{ inbox: 392, plan: 400, list: 360, board: 360 \}/,
  );
  expect(source).toMatch(
    /id="list"[\s\S]*?defaultSize=\{\s*splitMode === "flow" \? undefined : LIST_WIDTH\[splitMode\]/,
  );
});
