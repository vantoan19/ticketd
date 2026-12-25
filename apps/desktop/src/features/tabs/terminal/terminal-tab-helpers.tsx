import { Eye, EyeOff, Terminal, TriangleAlert } from "@/features/tabs/icons";
import { useMenuParts } from "@/components/ui/menu-parts";

/**
 * Terminal tab icon matching Design v4:
 * - Failed command / nonzero exit: destructive triangle-alert (plus quiet eye-off if hidden)
 * - Hidden from agents: crossed eye (`EyeOff`) replacing the terminal icon
 * - Normal terminal: terminal icon
 * - Running: 6px `--teal` dot on the top-right corner
 */
export function TerminalTabIcon({
  running,
  failed,
  hidden,
}: {
  running: boolean;
  failed: boolean;
  hidden: boolean;
}) {
  return (
    <>
      <span className="term-tab-symbol" data-terminal-tab-icon="">
        {failed ? (
          <TriangleAlert
            size={15}
            className="term-tab-err"
            data-terminal-error-icon=""
            aria-hidden="true"
          />
        ) : hidden ? (
          <EyeOff size={15} data-terminal-hidden-icon="" aria-hidden="true" />
        ) : (
          <Terminal size={15} data-terminal-shell-icon="" aria-hidden="true" />
        )}
        {running && !failed && (
          <span
            className="term-tab-dot"
            data-terminal-running-dot=""
            aria-hidden="true"
          />
        )}
      </span>
      {failed && hidden && (
        <EyeOff
          size={12}
          className="term-tab-hidden-badge"
          data-terminal-hidden-icon=""
          aria-hidden="true"
        />
      )}
    </>
  );
}

/** Leading context menu item for toggling agent read visibility on a terminal tab. */
export function TerminalTabMenuRows({
  hidden,
  disabled = false,
  onToggleHidden,
}: {
  hidden: boolean;
  disabled?: boolean | undefined;
  onToggleHidden: () => void;
}) {
  const { Item } = useMenuParts();
  return (
    <Item disabled={disabled} onSelect={onToggleHidden}>
      {hidden ? <Eye aria-hidden="true" /> : <EyeOff aria-hidden="true" />}
      {hidden ? "Show to agents" : "Hide from agents"}
    </Item>
  );
}
