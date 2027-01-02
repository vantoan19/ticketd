import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useMenuParts } from "@/components/ui/menu-parts";
import type { Template } from "./template-file";

export function YoursRows({
  onShare,
  onDelete,
}: {
  onShare: () => void;
  onDelete: () => void;
}) {
  const { Item } = useMenuParts();
  return (
    <>
      <Item onSelect={onShare}>
        <DesktopIcon name="Upload" size="inherit" />
        Share file…
      </Item>
      <Item onSelect={onDelete} variant="destructive">
        <DesktopIcon name="Trash2" size="inherit" />
        Delete
      </Item>
    </>
  );
}

export function OpenedFrom({
  name,
  template,
  added,
  onKeep,
}: {
  name: string;
  template: Template;
  added: boolean;
  onKeep: () => void;
}) {
  const { version } = JSON.parse(template.file) as { version: number };
  return (
    <div className="tpl-opened">
      <DesktopIcon name="FileText" />
      <p>
        Opened from <strong>{name}</strong>, version {version} by{" "}
        {template.data.author}.{!added && " Nothing was added yet."}
      </p>
      <Button type="button" variant="outline" size="compact" onClick={onKeep}>
        Keep this template
      </Button>
    </div>
  );
}
