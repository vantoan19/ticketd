/** The controls an Agent offers for the screen you are at, which you turn yourself. */
import { useContext, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Tooltip } from "@/components/ui/tooltip";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { DesignControl } from "@/lib/api/bindings/DesignControl";
import {
  designHand,
  type DesignControlValue,
  type DesignEdit,
  type DesignValueEdit,
} from "@/lib/api/design-hand";
import { LAYER, useBackLayer } from "@/lib/back-layers";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { CanvasPanel } from "../canvas/floats";
import { destinationsOf } from "../design-model";
import { TweakContext } from "./context";
import "./tweaks.css";

export function TweaksButton({
  design,
  at,
  openAt,
  onOpen,
  onClose,
}: {
  design: ArtifactDesign;
  /** The screen the person is at; null while everything is in view. */
  at: string | null;
  openAt: string | null;
  onOpen: (screen: string) => void;
  onClose: () => void;
}) {
  // Closing it gives the keys back to the button that opened it.
  const button = useRef<HTMLButtonElement>(null);
  const was = useRef(openAt);
  useEffect(() => {
    const held = document.activeElement;
    if (was.current && !openAt && (!held || held === document.body))
      button.current?.focus({ preventScroll: true });
    was.current = openAt;
  }, [openAt]);
  // The panel belongs to one screen.
  useEffect(() => {
    if (openAt && openAt !== at) onClose();
  }, [at, openAt, onClose]);
  if (!at || !design.controls.some((control) => control.screen === at))
    return null;
  return (
    <Button
      ref={button}
      variant="ghost"
      size="compact"
      data-tweaks-button=""
      aria-label="Tweaks"
      aria-expanded={openAt === at}
      onClick={() => (openAt === at ? onClose() : onOpen(at))}
    >
      <DesktopIcon name="SlidersHorizontal" size="inherit" />
      <span className="design-word">Tweaks</span>
    </Button>
  );
}

/** "60px" as a person reads it. */
const said = (value: string) => value.replace(/^(-?[\d.]+)([a-z]+)$/, "$1 $2");

export function TweaksPanel({
  artifactId,
  versionId,
  screen,
  design,
  values,
  keep,
  drop,
  onClose,
}: {
  artifactId: string;
  versionId: string;
  screen: string;
  design: ArtifactDesign;
  /** The draft's value edits, oldest first. */
  values: readonly DesignValueEdit[];
  keep: (edits: DesignEdit[]) => void;
  drop: (edits: DesignEdit[]) => void;
  onClose: () => void;
}) {
  const store = useContext(TweakContext)!;
  const changes = useWorkspaceChange();
  const [read, setRead] = useState<{
    versionId: string;
    found: DesignControlValue[];
  }>();
  useEffect(() => {
    let current = true;
    designHand.controls(artifactId, versionId, screen).then(
      (found) => current && setRead({ versionId, found }),
      () => current && setRead({ versionId, found: [] }),
    );
    return () => {
      current = false;
    };
  }, [artifactId, versionId, screen, changes]);
  const found = read?.versionId === versionId ? read.found : null;

  // What this panel changed since it opened, which Cancel takes back.
  const made = useRef<DesignEdit[]>([]);
  const [changed, setChanged] = useState(false);
  useEffect(() => () => store.set({ turning: null, marked: null }), [store]);
  const cancel = () => {
    if (made.current.length) drop(made.current);
    made.current = [];
    onClose();
  };
  useBackLayer(true, cancel, LAYER.column);

  const body = useRef<HTMLDivElement>(null);
  const ready = !!found;
  useEffect(() => {
    if (ready)
      body.current
        ?.querySelector<HTMLElement>("input, button")
        ?.focus({ preventScroll: true });
  }, [ready]);

  const title = destinationsOf(design).get(screen)?.title ?? "";
  const controls = design.controls.filter((each) => each.screen === screen);
  const parts = [...new Set(controls.map((each) => each.part))];

  const row = (control: DesignControl) => {
    const there = found?.find((each) => each.id === control.id);
    const edit = there
      ? values
          .filter(
            (each) =>
              each.file === there.file && each.variable === control.variable,
          )
          .at(-1)
      : undefined;
    const value = there?.value === null ? null : (edit?.to ?? there?.value);
    if (!there || value == null)
      return (
        <p key={control.id} className="design-tweak-missing">
          {control.title}
          {there && <span>Not found on this screen</span>}
        </p>
      );
    const about = { file: there.file, variable: control.variable };
    const turn = (to: string) => {
      store.set({ turning: { ...about, value: to } });
    };
    const set = (to: string) => {
      store.set({ turning: null });
      if (to === value) return;
      const next: DesignEdit = {
        kind: "value",
        screen,
        ...about,
        from: value,
        to,
        digest: there.digest,
      };
      made.current = [...made.current, next];
      setChanged(true);
      keep([next]);
    };
    return (
      <div
        key={control.id}
        className="design-tweak"
        onPointerEnter={() => store.set({ marked: about })}
        onPointerLeave={() => store.set({ marked: null })}
        onFocus={() => store.set({ marked: about })}
        onBlur={() => store.set({ marked: null })}
      >
        {control.kind === "color" ? (
          <>
            <span>{control.title}</span>
            <div className="design-swatches">
              {control.choices.map((choice) => {
                const on = choice.value.toLowerCase() === value.toLowerCase();
                return (
                  <Tooltip key={choice.value} content={choice.title}>
                    <button
                      type="button"
                      aria-label={`${control.title}, ${choice.title}`}
                      aria-pressed={on}
                      style={{ background: choice.value }}
                      onClick={() => set(choice.value)}
                    >
                      {on && <DesktopIcon name="Check" size={15} />}
                    </button>
                  </Tooltip>
                );
              })}
            </div>
          </>
        ) : control.kind === "choice" ? (
          <>
            <span>{control.title}</span>
            <SegmentedControl
              aria-label={control.title}
              value={value}
              onValueChange={set}
              options={control.choices.map((choice) => ({
                value: choice.value,
                label: choice.title,
              }))}
            />
          </>
        ) : (
          <Slider control={control} value={value} onTurn={turn} onSet={set} />
        )}
      </div>
    );
  };

  return (
    <CanvasPanel title="Tweaks" onClose={onClose} onEscape={cancel}>
      <div ref={body} className="design-tweaks">
        {parts.map((part) => (
          <section key={part}>
            <p className="design-review-words">
              {title} · {part}
            </p>
            {controls.filter((each) => each.part === part).map(row)}
          </section>
        ))}
        {changed && (
          <Button variant="outline" size="sm" onClick={cancel}>
            Cancel
          </Button>
        )}
      </div>
    </CanvasPanel>
  );
}

/** A length or a number: the page follows while it moves, and letting go keeps it. */
function Slider({
  control,
  value,
  onTurn,
  onSet,
}: {
  control: DesignControl;
  value: string;
  onTurn: (value: string) => void;
  onSet: (value: string) => void;
}) {
  const unit = value.replace(/^-?[\d.]+/, "");
  const [moving, setMoving] = useState<string | null>(null);
  const shown = moving === null ? value : `${moving}${unit}`;
  const input = useRef<HTMLInputElement>(null);
  const latest = useRef({ onSet, unit });
  useEffect(() => {
    latest.current = { onSet, unit };
  });
  // The browser's own "change" comes when it is let go, and after each key.
  useEffect(() => {
    const element = input.current!;
    const let_go = () => {
      setMoving(null);
      latest.current.onSet(`${element.value}${latest.current.unit}`);
    };
    element.addEventListener("change", let_go);
    return () => element.removeEventListener("change", let_go);
  }, []);
  return (
    // The output would take a wrapping label's name, so the input has its own.
    <label>
      {control.title}
      <output>{said(shown)}</output>
      <input
        ref={input}
        type="range"
        aria-label={control.title}
        min={control.min!}
        max={control.max!}
        step={control.step!}
        value={moving ?? String(parseFloat(value))}
        aria-valuetext={said(shown)}
        onChange={(event) => {
          setMoving(event.target.value);
          onTurn(`${event.target.value}${unit}`);
        }}
      />
    </label>
  );
}
