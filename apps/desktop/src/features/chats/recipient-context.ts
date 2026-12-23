import { createContext, useContext } from "react";

/** The name of the Agent each addressed input was for, by message ID. */
export const AddressedContext = createContext<
  ReadonlyMap<string, { id: string; name: string }>
>(new Map());

/** The Agent a message, or the first addressed message of a turn, was for. */
export function useAskedAgent(...messageIds: string[]) {
  const addressed = useContext(AddressedContext);
  return messageIds
    .map((id) => addressed.get(id))
    .find((agent) => agent !== undefined);
}
