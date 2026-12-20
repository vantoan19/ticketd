import { expect, test } from "vitest";
import { fileTabTitle } from "@/features/chats/chat-file-tabs";

test("file tabs are titled with the file name, not the path", () => {
  expect(fileTabTitle("src/auth/cache.ts")).toBe("cache.ts");
  expect(fileTabTitle("C:\\repo\\a.ts")).toBe("a.ts");
  expect(fileTabTitle("README")).toBe("README");
});
