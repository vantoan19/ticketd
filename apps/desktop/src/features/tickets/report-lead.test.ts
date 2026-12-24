import { expect, test } from "vitest";
import { splitReportLead } from "./report-lead";

test.each([
  ["One order. Both retries agreed.", "One order.", "Both retries agreed."],
  ["Posted v1.2 to the shop. Try it.", "Posted v1.2 to the shop.", "Try it."],
  ["Done.\n\n- one\n- two", "Done.", "- one\n- two"],
])("leads with the first sentence of %j", (source, lead, rest) => {
  expect(splitReportLead(source)).toEqual({ lead, rest });
});

test.each([
  "- A list. Then more.",
  "## Heading",
  "**Fixed. Shipped** now.",
  "Send it? I can.",
  "Posted v1.2 to the shop.",
  "108 of 120 checks pass. The rest wait.",
  "One thing left: the receipt. It waits.",
  "The order holds on both phones, also after 11 minutes without signal. Look.",
])("leaves %j as it is written", (source) => {
  expect(splitReportLead(source)).toBeNull();
});
