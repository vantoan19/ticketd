/**
 * What can be done with one screen: the rows of its right-click menu and of the
 * "…" beside its name. A later part adds its row here.
 */
import { useContext } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useMenuParts } from "@/components/ui/menu-parts";
import type { Destination } from "../design-model";
import { CanvasContext } from "./canvas-context";
import { useShare } from "./share";

export function ScreenMenuRows({
  item,
  here,
  edit,
}: {
  item: Destination;
  here: boolean;
  /** Writes the words that were right-clicked on the open screen. */
  edit?: (() => void) | undefined;
}) {
  const canvas = useContext(CanvasContext)!;
  const share = useShare(canvas.pictures);
  const { Item, Separator, Shortcut } = useMenuParts();
  return (
    <>
      <span hidden data-design-screen-menu="" />
      {!here && (
        <Item onSelect={() => canvas.open(item.id)}>
          <DesktopIcon name="Maximize2" size={14} />
          Open
          <Shortcut>↵</Shortcut>
        </Item>
      )}
      {canvas.comment && (
        <Item
          onSelect={() =>
            canvas.comment!.pick(item, {
              element: null,
              x: 0,
              y: 0,
              width: item.screen.width,
              height: item.screen.height,
            })
          }
        >
          <DesktopIcon name="MessageSquarePlus" size={14} />
          Comment
        </Item>
      )}
      {edit && (
        <Item onSelect={edit}>
          <DesktopIcon name="Pencil" size={14} />
          Edit text
        </Item>
      )}
      {canvas.move && (
        <Item onSelect={() => canvas.move!(item.id)}>
          <DesktopIcon name="Move" size={14} />
          Move
        </Item>
      )}
      {canvas.play && (
        <Item onSelect={() => canvas.play!(item.id)}>
          <DesktopIcon name="Play" size={14} />
          Play from here
        </Item>
      )}
      {share && (
        <>
          <Separator />
          <Item onSelect={() => void share.link(item)}>
            <DesktopIcon name="Link2" size={14} />
            Copy link
          </Item>
          <Item onSelect={() => void share.copyPicture(item)}>
            <DesktopIcon name="Copy" size={14} />
            Copy as picture
          </Item>
          <Item onSelect={() => void share.download(item)}>
            <DesktopIcon name="Download" size={14} />
            Download
          </Item>
        </>
      )}
    </>
  );
}
