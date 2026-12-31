/**
 * Sends what a person does one call at a time, in order. While a call runs, only
 * the newest pointer move is kept and wheel turns add up; nothing else is lost.
 */
import type { AgentBrowserInput } from "@/lib/api/bindings/AgentBrowserInput";

type Waiting = { number: number; input: AgentBrowserInput };

export function createInputQueue(
  send: (number: number, input: AgentBrowserInput) => Promise<void>,
) {
  const waiting: Waiting[] = [];
  let busy = false;

  async function run() {
    busy = true;
    for (let next; (next = waiting.shift());)
      await send(next.number, next.input);
    busy = false;
  }

  return (number: number, input: AgentBrowserInput) => {
    const last = waiting.at(-1);
    const before = last?.number === number ? last.input : undefined;
    if (
      input.kind === "mouse" &&
      input.action === "move" &&
      before?.kind === "mouse" &&
      before.action === "move"
    ) {
      last!.input = input;
    } else if (input.kind === "wheel" && before?.kind === "wheel") {
      last!.input = {
        ...input,
        across: before.across + input.across,
        down: before.down + input.down,
      };
    } else waiting.push({ number, input });
    if (!busy) void run();
  };
}
