import type { ChatClient } from "@/features/chats/client";

export function codexSkillSearch(
  client: ChatClient,
  folder: string | null,
  accountId: string | null | undefined,
) {
  return {
    key: JSON.stringify(["skills", folder, accountId ?? null]),
    load: () => client.harnessSkills("codex", folder, accountId ?? undefined),
  };
}
