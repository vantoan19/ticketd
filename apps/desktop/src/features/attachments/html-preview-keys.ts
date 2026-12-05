import type { KeyboardEvent } from "react";
import { matchesShortcut } from "@/lib/shortcuts";
import type { HtmlStageCommands } from "./HtmlStage";

export function openHtmlFindShortcut(
  event: KeyboardEvent,
  commands: HtmlStageCommands | null,
) {
  if (
    commands &&
    !(
      event.target instanceof HTMLElement &&
      event.target.closest(
        "[data-html-page-picker], [role='listbox'], [role='menu']",
      )
    ) &&
    matchesShortcut(event, "attachments-html-find")
  ) {
    event.preventDefault();
    commands.openFind();
    return true;
  }
  return false;
}
