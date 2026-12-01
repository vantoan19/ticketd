export function RecordOriginLine({
  parts,
}: {
  parts: (string | null | undefined)[];
}) {
  const text = parts.filter(Boolean).join(" · ");
  return text ? (
    <div className="text-(length:--text-caption) leading-(--text-caption-line) wrap-anywhere text-muted-foreground">
      {text}
    </div>
  ) : null;
}
