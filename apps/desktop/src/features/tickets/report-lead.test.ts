import { expect, test } from "vitest";
import { splitReportLead } from "./report-lead";

test.each([
  ["One order. Both retries agreed.", "One order.", "Both retries agreed."],
  ["Posted v1.2 to the shop.", "Posted v1.2 to the shop.", ""],
  ["Done.\n\n- one\n- two", "Done.", "- one\n- two"],
])("leads with the first sentence of %j", (source, lead, rest) => {
  expect(splitReportLead(source)).toEqual({ lead, rest });
});

test.each([
  "- A list. Then more.",
  "## Heading",
  "**Fixed. Shipped** now.",
  "Send it? I can.",
])("leaves %j as it is written", (source) => {
  expect(splitReportLead(source)).toBeNull();
});
