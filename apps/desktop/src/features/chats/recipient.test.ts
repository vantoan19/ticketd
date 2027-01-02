import { expect, test } from "vitest";
import { addressedItems } from "@/features/chats/recipient";

test("an answer names who gave it, also when its message named nobody", () => {
  const items = [
    { id: "m1", kind: "user" },
    { id: "r1", kind: "response" },
    { id: "m2", kind: "user" },
    { id: "r2", kind: "response" },
  ];
  const named = addressedItems(items, {
    choices: [],
    inputs: [{ message_id: "m1", agent_id: "b", agent_name: "Builder" }],
    unaddressed: [{ message_id: "m2", agent_id: "r", agent_name: "Reviewer" }],
  });
  expect(named.get("r1")?.name).toBe("Builder");
  expect(named.get("r2")?.name).toBe("Reviewer");
  // The message itself shows no "To".
  expect(named.has("m2")).toBe(false);
});
