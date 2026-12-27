import { expect, test } from "vitest";
import {
  describeJobRequest,
  proposedProfile,
} from "@/features/agents/proposed-profile";

const reply = (block: string) =>
  `Here is a draft.\n\n\`\`\`ticketd-agent\n${block}\n\`\`\`\n\nSay what to change.`;

test("a reply's proposed profile is read as profile changes", () => {
  expect(
    proposedProfile(
      reply(
        '{"name":"Payments reviewer","avatar":"P","description":"Finds double charges","instructions":"Check **retries**.\\n\\n```\\nidempotency\\n```"}',
      ),
    ),
  ).toEqual({
    name: "Payments reviewer",
    avatar: "P",
    description: "Finds double charges",
    instructions: "Check **retries**.\n\n```\nidempotency\n```",
  });
});

test("the last proposal wins, so a correction replaces the first draft", () => {
  expect(
    proposedProfile(
      `${reply('{"name":"First"}')}\n\n${reply('{"name":"Second"}')}`,
    ),
  ).toEqual({ name: "Second" });
});

test("a draft cannot choose what the Agent runs with or its handle", () => {
  expect(
    proposedProfile(
      reply(
        '{"name":"Ops","handle":"ops","runs_with":{"harness":"codex"},"permission":"full"}',
      ),
    ),
  ).toEqual({ name: "Ops" });
});

test.each([
  ["no block", "I need to know more first."],
  ["another language", '```json\n{"name":"Ops"}\n```'],
  ["broken JSON", reply('{"name":"Ops",')],
  ["no name", reply('{"instructions":"Be brief."}')],
  ["a blank name", reply('{"name":"  "}')],
])("%s proposes nothing", (_case, text) => {
  expect(proposedProfile(text)).toBeNull();
});

test("the request carries the person's description and asks for nothing to be saved", () => {
  const request = describeJobRequest("  Review our release notes.  ");
  expect(request).toContain("Review our release notes.");
  expect(request).toContain("```ticketd-agent");
  expect(request).toContain("Do not create or change an Agent yourself");
});
