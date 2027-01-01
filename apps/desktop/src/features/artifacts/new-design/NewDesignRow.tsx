import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenuItem,
  DropdownMenuSeparator,
} from "@/components/ui/dropdown-menu";
import { useStatusLine } from "@/components/ui/use-status-line";
import type { OwnerTabs } from "@/features/tabs/owner-tabs";
import { describeFailure } from "@/lib/api/describe-failure";
import { designNew } from "@/lib/api/design-new";
import { typeIcons } from "../artifact-words";
import { newDesignTarget } from "./new-design-tab";

/** New Design under a Chat's `+`: the Design belongs to this Chat. */
export function NewDesignRow({
  chatId,
  store,
}: {
  chatId: string;
  store: OwnerTabs;
}) {
  const statusLine = useStatusLine();
  async function start() {
    try {
      await designNew.start(chatId);
      store.open(newDesignTarget(chatId), { keep: true });
    } catch (reason) {
      statusLine.show({
        tone: "error",
        message: describeFailure(reason, "start a New Design").sentence,
      });
    }
  }
  return (
    <>
      <DropdownMenuItem onSelect={() => void start()}>
        <DesktopIcon name={typeIcons.design} size="inherit" />
        <span>New Design</span>
      </DropdownMenuItem>
      <DropdownMenuSeparator />
    </>
  );
}
