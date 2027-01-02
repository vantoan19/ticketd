import { useEffect, useState } from "react";
import { useChatClient, type HarnessOptions } from "@/features/chats/client";

/** What each Harness offers, for the models a handoff names and changes. */
export function useHarnessModels(harnessIds: readonly string[]) {
  const client = useChatClient();
  const [read, setRead] = useState<ReadonlyMap<string, HarnessOptions>>(
    () => new Map(),
  );
  const asked = [...new Set(harnessIds)].sort().join(" ");
  useEffect(() => {
    let current = true;
    for (const id of asked ? asked.split(" ") : [])
      void client.harnessOptions(id).then(
        (options) => {
          if (current) setRead((last) => new Map(last).set(id, options));
        },
        () => {},
      );
    return () => {
      current = false;
    };
  }, [client, asked]);
  return read;
}

/** A model by name; without a choice, the one the Harness starts with. */
export function modelName(
  options: HarnessOptions | undefined,
  id: string | undefined,
) {
  const model = options?.models.find((one) =>
    id ? one.id === id : one.is_default,
  );
  return model ? (model.runs_as ?? model.label) : id;
}
