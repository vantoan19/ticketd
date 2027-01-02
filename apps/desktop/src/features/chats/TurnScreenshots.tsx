import { useCallback, useContext, useEffect, useMemo, useState } from "react";
import { ChevronRight, Image } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import type { ScreenshotPair } from "@/features/tabs/owner-tabs";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import {
  useChatClient,
  type PictureComparison,
  type StepPicture,
  type TurnScreenshotReport,
} from "./client";
import { ChatFilesContext } from "./files";
import {
  usePictureSource,
  watchStepPictures,
} from "./step-picture-availability";
import type { Turn } from "./model";
import { stepScreenshots } from "./step-screenshots";
import "./turn-screenshots.css";

type Region = NonNullable<NonNullable<PictureComparison>["region"]>;

function Screenshot({
  chatId,
  picture,
  label,
  pair,
  region,
  onFailure,
}: {
  chatId: string;
  picture: StepPicture;
  label: string;
  pair?: ScreenshotPair | undefined;
  region?: Region | undefined;
  onFailure: (id: string) => void;
}) {
  const { preview } = useContext(ChatFilesContext);
  const { source, problem, failed } = usePictureSource(chatId, picture, false);
  useEffect(() => {
    if (problem) onFailure(picture.id);
  }, [onFailure, picture.id, problem]);
  const { width, height } = picture;
  const [x, y, w, h] = region ?? [];
  const crop =
    width &&
    height &&
    x !== undefined &&
    y !== undefined &&
    w &&
    h &&
    x + w <= width &&
    y + h <= height &&
    Math.max(w / width, h / height) < 0.5;
  const zoom =
    crop && width && height && w && h
      ? Math.min(3, width / (2 * w), height / (2 * h))
      : 1;
  const position =
    crop && width && height && w && h
      ? `${(100 * (x + w / 2)) / width}% ${(100 * (y + h / 2)) / height}%`
      : undefined;
  const image = source && (
    <img
      src={source}
      alt={preview ? "" : label}
      draggable={false}
      onError={() => failed()}
      style={
        position
          ? { transform: `scale(${zoom})`, transformOrigin: position }
          : undefined
      }
    />
  );
  return (
    <figure className="chat-turn-screenshot">
      {preview ? (
        <button
          className="chat-step-picture"
          type="button"
          aria-label={`Open ${label.toLowerCase()}`}
          onClick={(event) =>
            preview(
              {
                kind: "pictures",
                pictureId: picture.id,
                title: "Screenshots",
                ...(pair && { pair }),
              },
              event.currentTarget,
            )
          }
        >
          {image}
        </button>
      ) : (
        <div className="chat-step-picture">{image}</div>
      )}
      <figcaption className="chat-fine">
        {label}
        {picture.capture?.viewport &&
          ` · ${picture.capture.viewport.width} × ${picture.capture.viewport.height}`}
        {position && " · close-up"}
      </figcaption>
    </figure>
  );
}

type Source = NonNullable<Turn["screenshots"]>;

export function TurnScreenshots({
  chatId,
  source,
}: {
  chatId: string;
  source: Source;
}) {
  const [ref, near] = useNearViewport<HTMLDivElement>("screen");
  const client = useChatClient();
  const [loaded, setLoaded] = useState<{
    chatId: string;
    source: Source;
    report: TurnScreenshotReport;
  }>();
  useEffect(() => {
    if (!near) return;
    let active = true;
    void client.turnScreenshots(chatId, source.stepId).then(
      (report) => {
        if (active) setLoaded({ chatId, source, report });
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [client, chatId, near, source]);
  const evidence =
    loaded?.chatId === chatId && loaded.source === source
      ? loaded.report
      : null;
  return (
    <div ref={ref} className="chat-turn-screenshots">
      {near && evidence && (
        <AvailableScreenshots
          chatId={chatId}
          source={source}
          evidence={evidence}
        />
      )}
    </div>
  );
}

function AvailableScreenshots({
  chatId,
  source: { stepId, history },
  evidence,
}: {
  chatId: string;
  source: Source;
  evidence: NonNullable<TurnScreenshotReport>;
}) {
  const client = useChatClient();
  const { preview } = useContext(ChatFilesContext);
  const [available, setAvailable] = useState<ReadonlySet<string> | null>(null);
  const [failed, setFailed] = useState<ReadonlySet<string>>(new Set());
  const [selected, setSelected] = useState<"before" | "after">("after");
  const [compared, setCompared] = useState<{
    key: string;
    result: PictureComparison;
  }>();
  const beforeId = evidence.before?.id;
  const afterId = evidence.after.id;
  useEffect(
    () =>
      watchStepPictures(client, chatId, (ids) => {
        setAvailable(ids);
        if (!beforeId || !ids?.has(beforeId) || !ids.has(afterId))
          setCompared(undefined);
      }),
    [client, chatId, beforeId, afterId],
  );
  const visible = (id: string) => available?.has(id) && !failed.has(id);
  const before =
    evidence.before && visible(evidence.before.id)
      ? evidence.before.id
      : undefined;
  const after = visible(evidence.after.id) ? evidence.after.id : undefined;
  const pairKey = before && after ? `${before}:${after}` : undefined;
  useEffect(() => {
    if (!pairKey || !before || !after) return;
    let current = true;
    const setResult = (result: PictureComparison) => {
      if (current) setCompared({ key: pairKey, result });
    };
    void client
      .compareStepPictures(chatId, stepId, before, after)
      .then(setResult, () => setResult(null));
    return () => {
      current = false;
    };
  }, [client, chatId, stepId, pairKey, before, after]);
  const comparison =
    pairKey && compared?.key === pairKey ? compared.result : null;
  const pair = comparison && evidence.before;
  const name = useMemo(
    () =>
      pair
        ? stepScreenshots(history).find(({ picture }) => picture.id === afterId)
            ?.name
        : undefined,
    [pair, afterId, history],
  );
  const recent = evidence.pictures.filter(({ id }) => visible(id)).slice(-2);
  const onFailure = useCallback(
    (id: string) =>
      setFailed((ids) => (ids.has(id) ? ids : new Set([...ids, id]))),
    [],
  );
  if (!recent.length && !evidence.changed_since) return null;
  const changedSince =
    evidence.changed_since > 0
      ? `${evidence.changed_since} ${evidence.changed_since === 1 ? "file" : "files"} changed since`
      : undefined;
  const summary = [name, changedSince].filter(Boolean).join(" · ");
  return (
    <section aria-label="Turn screenshots">
      {pair && (
        <div
          className="chat-turn-screenshot-switch"
          role="group"
          aria-label="Screenshot comparison"
        >
          <Button
            type="button"
            variant={selected === "before" ? "secondary" : "ghost"}
            size="control"
            aria-pressed={selected === "before"}
            onClick={() => setSelected("before")}
          >
            Before
          </Button>
          <Button
            type="button"
            variant={selected === "after" ? "secondary" : "ghost"}
            size="control"
            aria-pressed={selected === "after"}
            onClick={() => setSelected("after")}
          >
            After
          </Button>
        </div>
      )}
      {recent.length > 0 && (
        <div
          className="chat-turn-screenshot-grid"
          data-selected={pair ? selected : undefined}
        >
          {(pair ? [pair, evidence.after] : recent).map((picture, index) => (
            <Screenshot
              key={picture.id}
              chatId={chatId}
              picture={picture}
              label={pair ? (index === 0 ? "Before" : "After") : "Screenshot"}
              pair={
                pair ? { stepId, before: pair.id, after: afterId } : undefined
              }
              region={comparison?.region ?? undefined}
              onFailure={onFailure}
            />
          ))}
        </div>
      )}
      {preview && evidence.pictures.length > 1 ? (
        <button
          type="button"
          data-chat-result-row=""
          aria-label={`All ${evidence.pictures.length} screenshots`}
          aria-description={summary || undefined}
          onClick={(event) =>
            preview(
              {
                kind: "pictures",
                pictureId: evidence.after.id,
                title: "Screenshots",
              },
              event.currentTarget,
            )
          }
        >
          <Image size={16} className="text-muted-foreground" aria-hidden />
          All {evidence.pictures.length} screenshots
          <ChevronRight
            size={12}
            className="text-muted-foreground"
            aria-hidden
          />
          {summary && (
            <span className="chat-result-meta ml-auto flex min-w-0 items-center">
              {name && <span className="truncate">{name}</span>}
              {name && changedSince && <span className="mx-1">·</span>}
              {changedSince && <span className="shrink-0">{changedSince}</span>}
            </span>
          )}
        </button>
      ) : (
        changedSince && <p className="chat-fine">{changedSince}</p>
      )}
      {comparison?.same && (
        <p className="chat-fine">Before and after look the same</p>
      )}
    </section>
  );
}
