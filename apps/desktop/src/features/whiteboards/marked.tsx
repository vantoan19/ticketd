import { pieces } from "./pieces";

/** A line with the words that were looked for marked. */
export function Marked({ text, words }: { text: string; words: string }) {
  return pieces(text, words.trim().toLowerCase()).map(([part, found], index) =>
    found ? (
      <mark className="wb-mk" key={index}>
        {part}
      </mark>
    ) : (
      part
    ),
  );
}
