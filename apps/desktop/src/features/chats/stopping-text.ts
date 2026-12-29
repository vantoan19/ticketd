const count = (n: number, one: string) => `${n} ${n === 1 ? one : `${one}s`}`;

/**
 * What quitting stops, as the subject of a sentence:
 * "1 Chat and 2 runs are", "1 run is". `one` is whether "it" or "them" follows.
 */
export function stoppingText(chats: number, runs: number) {
  const parts = [
    chats > 0 ? count(chats, "Chat") : "",
    runs > 0 ? count(runs, "run") : "",
  ].filter(Boolean);
  const one = chats + runs === 1;
  return { subject: `${parts.join(" and ")} ${one ? "is" : "are"}`, one };
}
