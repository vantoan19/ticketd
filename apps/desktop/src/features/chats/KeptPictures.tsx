import { useContext, useEffect, useState } from "react";
import {
  AgentBrowserClientContext,
  loadAgentBrowserClient,
} from "@/features/tabs/browser/agent/store";

/** What the person would keep, small. The desktop has them only while the question is open. */
export function KeptPictures({ request }: { request: string }) {
  const given = useContext(AgentBrowserClientContext);
  /** Null while they load. */
  const [pictures, setPictures] = useState<string[] | null>(null);
  useEffect(() => {
    let closed = false;
    void loadAgentBrowserClient(given)
      .then((client) => client.askedPictures(request))
      .then((found) => {
        if (!closed) setPictures(found);
      })
      .catch(() => {
        if (!closed) setPictures([]);
      });
    return () => {
      closed = true;
    };
  }, [given, request]);

  if (pictures === null) return null;
  // Nobody should say yes without knowing that they saw none.
  if (pictures.length === 0)
    return (
      <p className="chat-request-reason">
        ticketd can’t show the pictures here.
      </p>
    );
  return (
    <ul className="mt-2 flex flex-wrap gap-2">
      {pictures.map((png, index) => (
        <li key={index}>
          <img
            className="max-h-24 max-w-40 rounded-md border border-border"
            src={`data:image/png;base64,${png}`}
            alt={`Picture ${index + 1} of ${pictures.length}`}
          />
        </li>
      ))}
    </ul>
  );
}
