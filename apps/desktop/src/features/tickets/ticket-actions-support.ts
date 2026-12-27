import { useCopy } from "@/components/ui/use-copy";
import { useStatusLine } from "@/components/ui/use-status-line";

/** The Plans a ticket's menus choose from. */
export type PlanChoice = { id: string; name: string; archived: boolean };

export const ticketsLabel = (count: number) =>
  `${count} ${count === 1 ? "ticket" : "tickets"}`;

/** The shell command an agent runs to read this ticket's context. */
export function contextCommand(reference: string): string {
  return `ticketd context ${reference} --relationships --activities --evidence`;
}

/** Copies from a menu: the menu closes, so the status line says what happened. */
export function useCopyFromMenu() {
  const { copy } = useCopy();
  const statusLine = useStatusLine();
  return async (label: string, text: string | Promise<string>) => {
    const done = await copy(label, text);
    statusLine.show(
      done
        ? { message: `Copied ${label.toLowerCase()}` }
        : {
            tone: "error",
            message: `Couldn't copy the ${label.toLowerCase()}. Select it and copy it instead.`,
          },
    );
  };
}
