/**
 * The draft of one Design's edits by hand: read, added to, undone and saved. Every
 * step shows at once and is kept in the order it was made.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  designHand,
  type DesignEdit,
  type DesignHand,
  type DesignTextEdit,
  type DesignValueEdit,
} from "@/lib/api/design-hand";
import { useWorkspaceChange } from "@/lib/workspace-change";
import type { HandActions, HandLineState } from "./context";
import { drafted, edited } from "./model";

/** How long "Saved as v4." stands. */
const SAID_MS = 4_000;

/** The save made last: its line is said by the viewer of the new version. */
let lastSaved: { versionId: string; number: number; until: number } | undefined;

const justSaved = (versionId: string): HandLineState | null =>
  lastSaved?.versionId === versionId && Date.now() < lastSaved.until
    ? { kind: "saved", number: lastSaved.number }
    : null;

export function useHand({
  artifactId,
  versionId,
  design,
  old,
}: {
  artifactId: string;
  versionId: string;
  /** As the version has it; null while there is no usable list. */
  design: ArtifactDesign | null;
  /** An earlier version: nothing is edited and no draft is shown on it. */
  old: boolean;
}) {
  const changes = useWorkspaceChange();
  const [asked, setAsked] = useState(0);
  const [read, setRead] = useState<{
    artifactId: string;
    hand: DesignHand | null;
  }>();
  /** Steps that show and are not kept yet. */
  const [pending, setPending] = useState<DesignEdit[][]>([]);
  /** A new title or note that is still being written. */
  const [proposed, propose] = useState<DesignEdit[] | null>(null);
  const [said, setSaid] = useState<HandLineState | null>(() =>
    justSaved(versionId),
  );
  // Saved from this version: its draft stays on screen until the new version
  // opens, so that nothing jumps back.
  const [savedFrom, setSavedFrom] = useState<string>();
  const saved = useRef<string>(undefined);
  const spent = savedFrom === versionId;
  const [saving, setSaving] = useState(false);
  /** Why the draft of this Design could not be read. */
  const [unreadable, setUnreadable] = useState<string>();
  /** The panel was closed with these choices in it. */
  const [closed, setClosed] = useState("");
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const known = read?.artifactId === artifactId;
  const hand = known ? read.hand : null;

  const take = useCallback(
    (hand: DesignHand | null) => setRead({ artifactId, hand }),
    [artifactId],
  );
  const listed = !!design;
  useEffect(() => {
    if (!listed) return;
    let current = true;
    queue.current = queue.current.then(() => {
      if (saved.current === versionId) return;
      return designHand.get(artifactId).then(
        (hand) => {
          if (!current) return;
          setUnreadable(undefined);
          take(hand);
        },
        // The Design reads without its draft, and cannot be edited.
        (error: unknown) => {
          if (!current) return;
          const { sentence } = describeFailure(
            error,
            "read your edits by hand",
          );
          setUnreadable(sentence);
        },
      );
    });
    return () => {
      current = false;
    };
  }, [artifactId, versionId, listed, changes, asked, take]);
  useEffect(() => {
    const listening = designHand.changed(
      (changed) => changed === artifactId && setAsked((n) => n + 1),
    );
    return () => {
      void listening.then((stop) => stop()).catch(() => {});
    };
  }, [artifactId]);
  useEffect(() => {
    if (said?.kind !== "saved") return;
    const timer = setTimeout(() => setSaid(null), SAID_MS);
    return () => clearTimeout(timer);
  }, [said]);

  /** One after another, so that a quick Undo comes after what it undoes. */
  const run = useCallback((task: () => Promise<void>, what: string) => {
    queue.current = queue.current.then(task).catch((error: unknown) => {
      setPending([]);
      setSaid({
        kind: "failed",
        words: describeFailure(error, what).sentence,
      });
      setAsked((n) => n + 1);
    });
  }, []);

  const here = !old && !!hand && hand.version_id === versionId;
  const choices = useMemo(() => (here ? hand!.choices : []), [here, hand]);
  const question = choices.map((choice) => choice.id).join("\n");
  const reviewing = choices.length > 0 && closed !== question;
  const steps = useMemo(
    () => [...(here ? hand!.steps : []), ...pending],
    [here, hand, pending],
  );
  const kept = useMemo(
    () => (design && steps.length ? edited(design, steps) : design),
    [design, steps],
  );
  const shown = useMemo(
    () => (kept && proposed ? edited(kept, [proposed]) : kept),
    [kept, proposed],
  );
  const several = !!design && design.screens.length + design.states.length > 1;
  /** A screen may be moved and a note added. */
  const editable = known && !old && several && !spent;
  /** Words may be changed on a Design of one screen too. */
  const writable = known && !old && !spent;
  const texts = useMemo(
    () =>
      steps
        .flat()
        .filter((edit): edit is DesignTextEdit => edit.kind === "text"),
    [steps],
  );
  const values = useMemo(
    () =>
      steps
        .flat()
        .filter((edit): edit is DesignValueEdit => edit.kind === "value"),
    [steps],
  );
  const drop = useCallback(
    (edits: DesignEdit[]) => {
      setSaid(null);
      run(
        async () => take(await designHand.drop(artifactId, edits)),
        "cancel these changes",
      );
    },
    [artifactId, run, take],
  );
  const ask = useCallback(
    async (screen: string, words: string, address: string) => {
      // What was just written is kept before the next is asked about.
      await queue.current;
      return designHand.words(artifactId, versionId, screen, words, address);
    },
    [artifactId, versionId],
  );

  const keep = useCallback(
    (edits: DesignEdit[]) => {
      setSaid(null);
      setPending((now) => [...now, edits]);
      run(async () => {
        take(await designHand.keep(artifactId, versionId, edits));
        setPending((now) => now.slice(1));
      }, "keep this change");
    },
    [artifactId, versionId, run, take],
  );
  const step = useCallback(
    (back: boolean) => {
      if (saved.current === versionId) return;
      setSaid(null);
      run(
        async () => take(await designHand.step(artifactId, back)),
        back ? "undo" : "redo",
      );
    },
    [artifactId, versionId, run, take],
  );
  const words = design && steps.length ? drafted(kept!, steps) : "";
  const note = useRef(words);
  useEffect(() => {
    note.current = words;
  });
  const actions = useMemo<HandActions>(
    () => ({
      line: unreadable
        ? { kind: "unreadable", words: unreadable }
        : said?.kind === "failed"
          ? said
          : (words && !spent) || choices.length
            ? { kind: "draft", words }
            : said,
      choices,
      number: here ? hand!.version_number : null,
      draft: here ? hand! : null,
      reviewing,
      review: (open) => setClosed(open ? "" : question),
      decide: (choice, side) =>
        run(
          async () => take(await designHand.decide(artifactId, choice, side)),
          "keep this choice",
        ),
      saving,
      unsaved: spent ? 0 : steps.length,
      undo: () => step(true),
      redo: () => step(false),
      save: () => {
        setSaving(true);
        run(async () => {
          const made = await designHand.save(
            crypto.randomUUID(),
            artifactId,
            note.current,
          );
          if (made.status !== "saved")
            return take(await designHand.get(artifactId));
          lastSaved = {
            versionId: made.version_id,
            number: made.number,
            until: Date.now() + SAID_MS,
          };
          saved.current = versionId;
          setSavedFrom(versionId);
          setSaid({ kind: "saved", number: made.number });
        }, "save this version");
        queue.current = queue.current.then(() => setSaving(false));
      },
      discard: () =>
        run(async () => {
          await designHand.discard(artifactId);
          setUnreadable(undefined);
          take(null);
        }, "discard these changes"),
    }),
    [
      unreadable,
      said,
      words,
      saving,
      step,
      run,
      take,
      artifactId,
      choices,
      here,
      hand,
      reviewing,
      question,
      spent,
      steps,
      versionId,
    ],
  );
  return {
    design: shown,
    editable,
    writable,
    keep,
    propose,
    actions,
    texts,
    values,
    drop,
    ask,
  };
}
