/** A discussion's composer draws no model or account: the Chat's menu has them. */
import {
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
} from "@/components/ui/dropdown-menu";
import type { ChatState } from "@/features/chats/client";
import { shownOf } from "@/features/chats/composer-settings";

const SETTINGS = [
  ["model", "Model"],
  ["effort", "Effort"],
] as const;

export function AgentSettingsMenu({
  chat,
  onChange,
}: {
  chat: ChatState;
  onChange: (setting: "model" | "effort", value: string) => void;
}) {
  const account =
    chat.harness.id === "codex"
      ? (chat.codex_account?.name ?? "System login")
      : null;
  const settings = SETTINGS.flatMap(([key, name]) => {
    const setting = chat.settings?.[key];
    return setting?.changeable && setting.options.length
      ? [{ key, name, setting }]
      : [];
  });
  if (!account && !settings.length) return null;
  return (
    <>
      <DropdownMenuGroup>
        {settings.map(({ key, name, setting }) => (
          <DropdownMenuSub key={key}>
            <DropdownMenuSubTrigger>{name}</DropdownMenuSubTrigger>
            <DropdownMenuSubContent>
              <DropdownMenuRadioGroup
                value={shownOf(setting) ?? ""}
                onValueChange={(value) => onChange(key, value)}
              >
                {setting.options.map((option) => (
                  <DropdownMenuRadioItem key={option.id} value={option.id}>
                    {option.label}
                  </DropdownMenuRadioItem>
                ))}
              </DropdownMenuRadioGroup>
            </DropdownMenuSubContent>
          </DropdownMenuSub>
        ))}
        {account && <DropdownMenuLabel>Account: {account}</DropdownMenuLabel>}
      </DropdownMenuGroup>
      <DropdownMenuSeparator />
    </>
  );
}
