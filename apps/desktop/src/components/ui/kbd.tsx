import * as React from "react";
import { cn } from "cn";
import { keyGlyph, spokenKeys, type ShortcutBinding } from "@/lib/shortcuts";
import "./patterns.css";

/**
 * One key. `inverted` sits on a dark fill, the tooltip chip or a primary
 * button: no background, the text colour of its parent and a faint ring drawn
 * from it. Write keys through `KeyChords` (platform glyphs from the shortcut
 * registry) rather than by hand.
 */
function Kbd({
  className,
  tone = "default",
  ...props
}: React.ComponentProps<"kbd"> & { tone?: "default" | "inverted" }) {
  return (
    <kbd
      data-slot="kbd"
      data-tone={tone === "inverted" ? "inverted" : undefined}
      className={cn(
        "inline-flex min-w-5 items-center justify-center rounded-sm px-1 font-mono text-xs leading-5",
        tone === "inverted"
          ? "min-w-4 leading-4 text-current ring-1 ring-current/30 ring-inset"
          : "bg-(--surface) text-secondary-foreground shadow-(--shadow-border-base)",
        className,
      )}
      {...props}
    />
  );
}

/**
 * Keys as chips with this platform's glyphs ("⌘ ⇧ N" on macOS, "Ctrl Shift N"
 * elsewhere); alternatives are joined by "or". Pass a registry entry's `keys`.
 * Read aloud as words ("Command plus Shift plus N").
 */
function KeyChords({
  keys,
  spoken,
  sequences,
  sequenceStyle = "words",
  tone = "default",
  className,
}: {
  keys: readonly (readonly string[])[];
  /** What is read aloud when it lists more alternatives than `keys` shows. */
  spoken?: readonly (readonly string[])[];
  sequences?: ShortcutBinding["sequences"];
  sequenceStyle?: "words" | "compact";
  tone?: "default" | "inverted";
  className?: string;
}) {
  return (
    <span
      role="img"
      aria-label={spokenKeys(spoken ?? keys, undefined, sequences)}
      className={cn("ui-kbd-group", className)}
    >
      {sequences?.map((sequence, index) => (
        <span key={index} className="ui-kbd-group">
          {index > 0 && <span aria-hidden="true">or</span>}
          {sequence.map((chord, step) => (
            <span key={step} className="ui-kbd-group">
              {step > 0 && sequenceStyle === "words" && (
                <span aria-hidden="true" className="px-1 text-muted-foreground">
                  then
                </span>
              )}
              {chord.map((key) => (
                <Kbd key={key} tone={tone} aria-hidden="true">
                  {keyGlyph(key)}
                </Kbd>
              ))}
            </span>
          ))}
        </span>
      ))}
      {keys.map((chord, index) => (
        <span key={chord.join("+")} className="ui-kbd-group">
          {index > 0 && (
            <span aria-hidden="true" className="px-1 text-muted-foreground">
              or
            </span>
          )}
          {chord.map((key) => (
            <Kbd key={key} tone={tone} aria-hidden="true">
              {keyGlyph(key)}
            </Kbd>
          ))}
        </span>
      ))}
    </span>
  );
}

export { Kbd, KeyChords };
