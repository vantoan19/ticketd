import { plainText } from "./board-card";
/** The Markdown link to a board, as tickets, Documents and Chats resolve it. */
export const boardLink = (id: string, name: string) =>
  `[${name.replace(/[[\]]/g, "")}](ticketd://board/${id})`;
/** The Markdown link to a note, named by its first words. */
export const noteLink = (id: string, body: string) =>
  `[${
    plainText(body.split("\n").find((line) => line.trim()) ?? "")
      .replace(/[[\]]/g, "")
      .slice(0, 60) || "Note"
  }](ticketd://note/${id})`;
