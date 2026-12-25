/** A long name is cut in its middle, so its end and extension stay readable. */
export function MidName({
  name,
  className,
}: {
  name: string;
  className?: string;
}) {
  if (name.length < 16) return <span className={className}>{name}</span>;
  const dot = name.lastIndexOf(".");
  const cut =
    dot > 0 && name.length - dot < 7 ? Math.max(6, dot - 5) : name.length - 7;
  return (
    <span className={className ? `${className} name-mid` : "name-mid"}>
      <span>{name.slice(0, cut)}</span>
      <span>{name.slice(cut)}</span>
    </span>
  );
}
