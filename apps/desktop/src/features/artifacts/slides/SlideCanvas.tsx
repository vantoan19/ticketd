import type { CSSProperties } from "react";
import type {
  Deck,
  DeckFill,
  DeckShape,
  DeckSlide,
  DeckText,
} from "@/lib/api/artifact-viewers";

/**
 * One slide drawn `scale` times the deck's own size. Its colors, fonts and
 * lengths are the file's, so they are the only styles written here.
 */
export function SlideCanvas({
  deck,
  slide,
  scale,
  label,
}: {
  deck: Deck;
  slide: DeckSlide;
  scale: number;
  label: string;
}) {
  return (
    <div
      className="slide-canvas"
      role="group"
      aria-roledescription="slide"
      aria-label={label}
      style={{
        width: deck.width * scale,
        height: deck.height * scale,
        ...fillStyle(slide.background, deck),
      }}
    >
      {slide.shapes.map((shape, index) => (
        <Shape key={index} deck={deck} shape={shape} scale={scale} />
      ))}
    </div>
  );
}

function fillStyle(fill: DeckFill | null, deck: Deck): CSSProperties {
  if (!fill) return {};
  if (fill.kind === "solid") return { backgroundColor: fill.color };
  if (fill.kind === "picture")
    return {
      backgroundImage: `url("${deck.pictures[fill.picture]}")`,
      backgroundSize: "100% 100%",
    };
  const stops = fill.stops.map((stop) => `${stop.color} ${stop.at * 100}%`);
  // The file's angle turns from left to right; CSS from bottom to top.
  return {
    backgroundImage: `linear-gradient(${fill.angle + 90}deg, ${stops.join(", ")})`,
  };
}

function Shape({
  deck,
  shape,
  scale,
}: {
  deck: Deck;
  shape: DeckShape;
  scale: number;
}) {
  const width = shape.width * scale;
  const height = shape.height * scale;
  const stroke = shape.line ? Math.max(shape.line.width * scale, 0.5) : 0;
  const flip =
    shape.flip_h || shape.flip_v
      ? `scale(${shape.flip_h ? -1 : 1}, ${shape.flip_v ? -1 : 1})`
      : undefined;
  return (
    <div
      className="slide-shape"
      style={{
        left: shape.x * scale,
        top: shape.y * scale,
        width,
        height,
        transform: shape.rotation ? `rotate(${shape.rotation}deg)` : undefined,
      }}
    >
      {shape.geometry === "line" ? (
        <svg className="slide-line" style={{ transform: flip }}>
          <line
            x1={0}
            y1={0}
            x2={width}
            y2={height}
            stroke={shape.line?.color}
            strokeWidth={stroke}
          />
        </svg>
      ) : (
        <div
          className="slide-box"
          style={{
            ...fillStyle(shape.fill, deck),
            border: shape.line
              ? `${stroke}px solid ${shape.line.color}`
              : undefined,
            borderRadius: corners(shape.geometry, width, height),
            transform: flip,
          }}
        >
          {shape.picture && <Picture deck={deck} picture={shape.picture} />}
        </div>
      )}
      {shape.text && <Text text={shape.text} scale={scale} />}
    </div>
  );
}

/** A shape's own corners, which the file decides. */
function corners(
  geometry: DeckShape["geometry"],
  width: number,
  height: number,
) {
  if (geometry === "ellipse") return "50%";
  return geometry === "round_rect" ? Math.min(width, height) / 6 : undefined;
}

function Picture({
  deck,
  picture: { picture, crop, description },
}: {
  deck: Deck;
  picture: NonNullable<DeckShape["picture"]>;
}) {
  const across = 1 / Math.max(0.01, 1 - crop.left - crop.right);
  const down = 1 / Math.max(0.01, 1 - crop.top - crop.bottom);
  return (
    <img
      className="slide-picture"
      src={deck.pictures[picture]}
      alt={description}
      draggable={false}
      style={{
        width: `${across * 100}%`,
        height: `${down * 100}%`,
        left: `${-crop.left * across * 100}%`,
        top: `${-crop.top * down * 100}%`,
      }}
    />
  );
}

const ANCHORS = { top: "flex-start", middle: "center", bottom: "flex-end" };

function Text({ text, scale }: { text: DeckText; scale: number }) {
  const [left, top, right, bottom] = text.inset;
  return (
    <div
      className="slide-text"
      style={{
        justifyContent: ANCHORS[text.anchor],
        padding: [top, right, bottom, left]
          .map((inset) => `${inset * scale}px`)
          .join(" "),
        whiteSpace: text.wrap ? "pre-wrap" : "pre",
      }}
    >
      {text.paragraphs.map((paragraph, index) => (
        <p
          key={index}
          style={{
            textAlign: paragraph.align,
            lineHeight: 1.2 * paragraph.line_spacing,
            // The line is as tall as its runs; an empty one as its own size.
            fontSize: paragraph.runs.length ? 0 : paragraph.size * scale,
            minHeight: `${1.2 * paragraph.line_spacing}em`,
            marginTop: paragraph.space_before * scale,
            paddingLeft: paragraph.margin_left * scale,
            textIndent: paragraph.indent * scale,
          }}
        >
          {paragraph.bullet && (
            <span
              className="slide-bullet"
              style={{
                minWidth: Math.max(0, -paragraph.indent) * scale,
                color: paragraph.runs[0]?.color,
                fontSize: (paragraph.runs[0]?.size ?? paragraph.size) * scale,
              }}
            >
              {paragraph.bullet}{" "}
            </span>
          )}
          {paragraph.runs.map((run, position) => (
            <span
              key={position}
              style={{
                color: run.color,
                fontSize: run.size * scale,
                fontWeight: run.bold ? 700 : 400,
                fontStyle: run.italic ? "italic" : undefined,
                textDecoration: run.underline ? "underline" : undefined,
                letterSpacing: run.spacing * scale,
                fontFamily: run.font
                  ? `"${run.font.replace(/["\\]/g, "")}", var(--font-sans)`
                  : undefined,
              }}
            >
              {run.text}
            </span>
          ))}
        </p>
      ))}
    </div>
  );
}
