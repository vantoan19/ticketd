import { useEffect, useState } from "react";
import { useChatClient, type CodexAccount } from "@/features/chats/client";
import { useTrackedCodexAccounts } from "@/features/chats/harness-store";

/**
 * The named Codex accounts and the one new Chats use, for the lines that speak
 * for all of them. Read again whenever `checked` changes (a forced refresh).
 */
export function useCodexOverview(checked: unknown) {
  const client = useChatClient();
  const [read, setRead] = useState<{
    accounts: CodexAccount[];
    defaultId: string | null;
  }>({ accounts: [], defaultId: null });
  const profiles = useTrackedCodexAccounts(read.accounts.map(({ id }) => id));
  useEffect(() => {
    let current = true;
    void Promise.resolve()
      .then(() =>
        Promise.all([client.codexAccounts(), client.codexDefaultAccount()]),
      )
      .then(
        ([accounts, defaultId]) => {
          if (current) setRead({ accounts, defaultId });
        },
        // The rows keep their single-account lines; Codex settings say why.
        () => {},
      );
    return () => {
      current = false;
    };
  }, [client, checked]);
  return { ...read, profiles };
}
