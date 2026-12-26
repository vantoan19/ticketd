/** The Markdown link to a board, as tickets, Documents and Chats resolve it. */
export const boardLink = (id: string, name: string) =>
  `[${name.replace(/[[\]]/g, "")}](ticketd://board/${id})`;
