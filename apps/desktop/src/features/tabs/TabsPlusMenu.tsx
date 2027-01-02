import { DesktopIcon } from "@/components/ui/desktop-icon";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useRef, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Tooltip } from "@/components/ui/tooltip";
import { useBrowserSupported } from "@/lib/api/browser";
import { shortcutLabel } from "@/lib/shortcuts";

async function defaultChooseFolder(
  defaultPath?: string,
): Promise<string | null> {
  const picked = await openDialog({
    directory: true,
    multiple: false,
    ...(defaultPath && { defaultPath }),
  });
  return typeof picked === "string" && picked.length > 0 ? picked : null;
}

export type TabsPlusMenuProps = {
  onNewTerminal: (folderOverride?: string) => void;
  onPickFile?: () => void;
  /** Optional Browser tab creator. Rendered only when supported (hidden on Linux). */
  onNewBrowser?: (() => void) | undefined;
  /** Override platform browser support check (defaults to `useBrowserSupported()`). */
  browserSupported?: boolean | undefined;
  /** Default folder shown when opening the `Terminal in…` picker. */
  defaultFolder?: string | undefined;
  /** Injectable folder chooser for tests; defaults to `@tauri-apps/plugin-dialog`. */
  chooseFolder?: (() => Promise<string | null>) | undefined;
  disabled?: boolean | undefined;
  /** Rows over Terminal. Their choice keeps the focus it moves. */
  leading?: ReactNode;
};

/**
 * Reusable `+` dropdown menu for the Tabs panel header (Design v4):
 * - `Terminal` (`⌘T`)
 * - `Terminal in…` (directory chooser -> spawns terminal with `folderOverride`)
 * - `Browser` (when `onNewBrowser` is provided and supported; hidden on Linux)
 */
export function TabsPlusMenu({
  onNewTerminal,
  onPickFile,
  onNewBrowser,
  browserSupported,
  defaultFolder,
  chooseFolder,
  disabled = false,
  leading,
}: TabsPlusMenuProps) {
  const keepOpenedFocusRef = useRef(false);
  const detectedBrowserSupport = useBrowserSupported(
    undefined,
    Boolean(onNewBrowser) && browserSupported === undefined,
  );
  const showBrowser = Boolean(
    onNewBrowser && (browserSupported ?? detectedBrowserSupport),
  );

  const handleChooseFolder = () => {
    keepOpenedFocusRef.current = true;
    const picker = chooseFolder
      ? chooseFolder()
      : defaultChooseFolder(defaultFolder);
    void picker.then(
      (folder) => {
        if (folder) onNewTerminal(folder);
      },
      () => {},
    );
  };

  return (
    <DropdownMenu>
      <Tooltip content="New tab" fallbackSide="bottom">
        <DropdownMenuTrigger asChild>
          <Button
            type="button"
            variant="ghost"
            size="icon-compact"
            aria-label="New tab"
            disabled={disabled}
          >
            <DesktopIcon name="Plus" size="inherit" />
          </Button>
        </DropdownMenuTrigger>
      </Tooltip>
      <DropdownMenuContent
        align="end"
        sideOffset={6}
        className={leading ? "w-64" : "min-w-55"}
        onCloseAutoFocus={(event) => {
          if (!keepOpenedFocusRef.current) return;
          keepOpenedFocusRef.current = false;
          event.preventDefault();
        }}
      >
        {leading && (
          <div
            className="contents"
            onClickCapture={() => {
              keepOpenedFocusRef.current = true;
            }}
          >
            {leading}
          </div>
        )}
        {onPickFile && (
          <DropdownMenuItem onSelect={onPickFile}>
            <DesktopIcon name="FileText" size="inherit" />
            <span>File…</span>
          </DropdownMenuItem>
        )}
        <DropdownMenuItem
          onSelect={() => {
            keepOpenedFocusRef.current = true;
            onNewTerminal();
          }}
        >
          <DesktopIcon name="Terminal" size="inherit" />
          <span>Terminal</span>
          <DropdownMenuShortcut>
            {shortcutLabel("tabs-new-terminal")}
          </DropdownMenuShortcut>
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={handleChooseFolder}>
          <DesktopIcon name="FolderOpen" size="inherit" />
          <span>Terminal in…</span>
        </DropdownMenuItem>
        {showBrowser && onNewBrowser && (
          <DropdownMenuItem
            onSelect={() => {
              keepOpenedFocusRef.current = true;
              onNewBrowser();
            }}
          >
            <DesktopIcon name="Globe" size="inherit" />
            <span>Browser</span>
          </DropdownMenuItem>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
