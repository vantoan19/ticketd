/** Names in their tag colors, as the ticket will show them. */
export function Chips({
  entries,
}: {
  entries: readonly (readonly [string, string | undefined])[];
}) {
  return (
    <span className="tpl-chips tpl-row-chips">
      {entries.map(([name, color]) => (
        <span key={name} className="tpl-chip">
          <span className="tpl-chip-mark" aria-hidden="true">
            <i data-color={color} />
          </span>
          {name}
        </span>
      ))}
    </span>
  );
}
