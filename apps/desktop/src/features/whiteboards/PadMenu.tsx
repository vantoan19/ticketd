import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useMenuParts } from "@/components/ui/menu-parts";

/** Scratchpad's menu. It is permanent: no rename, no Trash. */
export function PadMenuRows({
  onOpen,
  onCopy,
}: {
  onOpen: () => void;
  onCopy: () => void;
}) {
  const { Item, Separator } = useMenuParts();
  return (
    <>
      <Item onSelect={onOpen}>
        <DesktopIcon name="ArrowUpRight" size={14} />
        Open
      </Item>
      <Separator />
      <Item onSelect={onCopy}>
        <DesktopIcon name="Link2" size={14} />
        Copy link
      </Item>
    </>
  );
}
