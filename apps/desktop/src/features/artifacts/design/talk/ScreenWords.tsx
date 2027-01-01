/** An Agent's words, with the Design's screens named in them as ways to them. */
import { Fragment, type ReactNode } from "react";
import { useTalkActions } from "./actions";
import { named } from "./screen-names";

export function ScreenWords({ text }: { text: string }) {
  const { screens, showScreen } = useTalkActions();
  const parts: ReactNode[] = [];
  let from = 0;
  for (const { at, end, id } of named(text, screens)) {
    parts.push(
      <Fragment key={at}>
        {text.slice(from, at)}
        <button
          type="button"
          className="talk-screen"
          onClick={() => showScreen(id)}
        >
          {text.slice(at, end)}
        </button>
      </Fragment>,
    );
    from = end;
  }
  return (
    <>
      {parts}
      {text.slice(from)}
    </>
  );
}
