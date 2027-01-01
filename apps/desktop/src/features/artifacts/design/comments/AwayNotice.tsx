/** The Chat that made the Design cannot be asked: said once, at the top. */
import { useContext, useState } from "react";
import { CanvasNotice } from "../canvas/floats";
import { BesideChatContext } from "./beside";
import { CommentsContext } from "./context";

export function AwayNotice() {
  const comments = useContext(CommentsContext);
  // Beside a Chat, that Chat answers.
  const inChat = !!useContext(BesideChatContext);
  const [closed, setClosed] = useState<string | null>(null);
  const away = comments?.send.found?.away;
  if (!comments?.writable || inChat || !away || closed === comments.artifactId)
    return null;
  // Once somebody has made a Chat about the Design, there is nothing to choose.
  const row = comments.send.row;
  if (row?.kind === "chat" && !row.off) return null;
  return (
    <CanvasNotice
      title={away.replace(/\.$/, "")}
      sentence="Choose who should continue with this Design."
      actions={[
        {
          label: "Choose Agent",
          primary: true,
          run: () => comments.send.setMenu(true),
        },
      ]}
      onClose={() => setClosed(comments.artifactId)}
    />
  );
}
