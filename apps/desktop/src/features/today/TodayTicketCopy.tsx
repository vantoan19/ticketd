import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useMenuParts } from "@/components/ui/menu-parts";
import { useCopyText } from "@/components/ui/use-copy-text";

export function TodayTicketCopy({
  reference,
  title,
}: {
  reference: string;
  title?: string;
}) {
  const { Item } = useMenuParts();
  const copy = useCopyText();
  const label = title
    ? `${reference} ${title.replace(/[[\]]/g, "")}`
    : reference;
  return (
    <>
      <Item onSelect={() => copy("reference", reference)}>
        <DesktopIcon name="Copy" size="inherit" />
        Copy reference
      </Item>
      <Item
        onSelect={() =>
          copy("Markdown link", `[${label}](ticketd://ticket/${reference})`)
        }
      >
        <DesktopIcon name="Link2" size="inherit" />
        Copy Markdown link
      </Item>
    </>
  );
}
