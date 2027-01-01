import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { useChatClient } from "@/features/chats/client";
import { useCodexSignIn } from "@/features/chats/use-codex-sign-in";
import { agentPageId } from "@/features/settings/settings-routes";
import { SettingsNavigation } from "@/lib/settings-navigation";

/**
 * Signs in the Harness of the one who takes over. Codex signs in from here; for the
 * others this opens their page in Settings, which says how.
 */
export function SignInButton({
  chatId,
  harnessId,
  handoverId,
}: {
  chatId: string;
  harnessId: string;
  /** A sent message, which goes on once the sign-in is done. */
  handoverId?: string;
}) {
  const client = useChatClient();
  const goToSettings = useContext(SettingsNavigation);
  const signIn = useCodexSignIn(async () => {
    await client.checkAgain(chatId);
    if (handoverId) await client.startHandover?.(handoverId);
  });
  return (
    <Button
      type="button"
      variant="secondary"
      size="compact"
      disabled={signIn.busy}
      onClick={() => {
        if (harnessId === "codex") void signIn.signIn();
        else goToSettings?.(agentPageId(harnessId));
      }}
    >
      Sign in
    </Button>
  );
}
