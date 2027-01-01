// Where a right-click goes (spec decision 2): the first level that applies wins.
//   0 preview     an isolated loopback HTML/ZIP preview iframe keeps its own menu
//   1 native-edit editable text (input, textarea, contenteditable, Plate, CodeMirror)
//                 keeps the system menu: spelling, Look Up, Writing Tools, Cut/Copy/Paste
//   2 dev-inspect Shift held in a development build: the WebView menu with Inspect Element
//   3 selection   non-collapsed read-only prose selection: ticketd's selection menu
//   4 record      a record target (ContextMenuTarget) opens its own menu
//   5 suppress    blank chrome: no raw WebView menu
export type ContextMenuRoute =
  | { kind: "preview" }
  | { kind: "native-edit" }
  | { kind: "dev-inspect" }
  | { kind: "selection"; text: string }
  | { kind: "record" }
  | { kind: "suppress" };

/** Plain data for one right-click (or ContextMenu key), so the policy stays pure. */
export type ContextMenuInput = {
  /** The element under the pointer; null when the event had no element target. */
  target: Element | null;
  shiftKey: boolean;
  /** `import.meta.env.DEV`: Shift+Right-click reaches the WebView's Inspect Element. */
  dev: boolean;
  /**
   * The text of a non-collapsed, read-only prose selection that the click
   * landed on (see `selectedProse`); empty when there is none.
   */
  selectionText?: string;
  /** The click is inside a ContextMenuTarget that has a menu. */
  record?: boolean;
};

/** Text-entry inputs; buttons, checkboxes and the like have no native edit menu. */
const NON_TEXT_INPUT =
  "button, checkbox, radio, submit, reset, image, file, range, color";
/**
 * Editable text: native text areas and anything contenteditable, which covers
 * PlateJS and CodeMirror while they are editable. A read-only editor (a locked
 * Document, a code block shown for reading) sets contenteditable=false and is
 * read-only prose, so its selection gets the selection menu.
 */
const EDITABLE =
  "textarea, [contenteditable]:not([contenteditable=false]), [role=textbox]:not([contenteditable=false]):not([aria-readonly=true])";
/** Sandboxed preview frames render their own page and keep their own menu. */
const PREVIEW = "iframe, embed, object, webview";

function isTextInput(element: Element) {
  return (
    element.tagName === "INPUT" &&
    !NON_TEXT_INPUT.split(", ").includes(
      (element.getAttribute("type") ?? "text").toLowerCase(),
    )
  );
}

/** Whether the element is, or sits inside, editable text that keeps the system menu. */
export function isEditableTarget(target: Element | null) {
  const input = target?.closest("input");
  if (input && isTextInput(input)) return true;
  return Boolean(target?.closest(EDITABLE));
}

/**
 * The first rule that applies wins (see the header): preview, native-edit,
 * dev-inspect, selection, record, then suppress. Pure: no DOM reads beyond the
 * given element's ancestry.
 */
export function routeContextMenu(input: ContextMenuInput): ContextMenuRoute {
  const { target, shiftKey, dev, selectionText = "", record = false } = input;
  if (target?.closest(PREVIEW)) return { kind: "preview" };
  if (isEditableTarget(target)) return { kind: "native-edit" };
  if (dev && shiftKey) return { kind: "dev-inspect" };
  if (selectionText.trim()) return { kind: "selection", text: selectionText };
  if (record) return { kind: "record" };
  return { kind: "suppress" };
}

/**
 * The selected text a right-click on `target` should offer the selection menu
 * for: non-collapsed, outside editable text, and touching the clicked element.
 * Empty string otherwise.
 */
export function selectedProse(
  selection: Selection | null,
  target: Element | null,
) {
  if (!selection || selection.isCollapsed || selection.rangeCount === 0)
    return "";
  // The right-click itself selected the word under it (macOS WebKit does): no
  // selection was there when the button went down, so the record keeps its menu.
  if (selectionAtRightPress === false) return "";
  const anchor = selection.anchorNode;
  const focus = selection.focusNode;
  const parent = (node: Node | null) =>
    node instanceof Element ? node : (node?.parentElement ?? null);
  if (isEditableTarget(parent(anchor)) || isEditableTarget(parent(focus)))
    return "";
  if (target) {
    let touches = false;
    for (let i = 0; i < selection.rangeCount; i++)
      touches ||= selection.getRangeAt(i).intersectsNode(target);
    if (!touches) return "";
  }
  return selection.toString();
}

/**
 * Whether a selection existed when the latest secondary click went down, before
 * the platform's default action could select the word under the pointer. Null
 * when the latest press was another click or a key (a ContextMenu key, a test).
 */
let selectionAtRightPress: boolean | null = null;

/**
 * Remembers, at each pointer press, whether text was already selected (the
 * shell guard installs it in the capture phase, so it runs before the press's
 * default action). Only a selection the person made before right-clicking
 * routes to the selection menu. Control+click counts: macOS treats it as the
 * secondary click and selects the word for it too; other platforms never turn
 * it into a contextmenu, so the snapshot goes unused there.
 */
export function notePointerPress(
  event: Pick<PointerEvent, "button"> & { ctrlKey?: boolean },
) {
  if (event.button !== 2 && !(event.button === 0 && event.ctrlKey)) {
    selectionAtRightPress = null;
    return;
  }
  const selection = window.getSelection();
  selectionAtRightPress = Boolean(selection && !selection.isCollapsed);
}

/**
 * Clears a word selection the secondary click itself made (macOS WebKit selects
 * the word under the pointer), so a record's menu or a suppressed click leaves
 * no stray highlight. A selection made before the click stays.
 */
export function dropPressSelection() {
  if (selectionAtRightPress !== false) return;
  const selection = window.getSelection();
  if (selection && !selection.isCollapsed) selection.removeAllRanges();
}

/**
 * A key press ends the click's claim (the shell guard runs this on keydown), so
 * a ContextMenu key or Shift+F10 reads the selection as it is now, including one
 * made with the keyboard after the click.
 */
export function forgetPointerPress() {
  selectionAtRightPress = null;
}

export type SelectionMenuHandler = (event: MouseEvent, text: string) => void;

let selectionHandler: SelectionMenuHandler | null = null;

/**
 * Registers the selection menu (the right-click menu for selected read-only
 * text). The shell guard and ContextMenuTarget call it after `preventDefault()`
 * when the route is "selection", with the right-click event (for its pointer
 * position) and the selected text. Pass null to unregister. One handler at a
 * time: the last registration wins, and its cleanup should pass null.
 */
export function setSelectionMenuHandler(handler: SelectionMenuHandler | null) {
  selectionHandler = handler;
}

/** Hands a "selection" route to the registered handler; false when none is registered. */
export function openSelectionMenu(event: MouseEvent, text: string) {
  if (!selectionHandler) return false;
  selectionHandler(event, text);
  return true;
}

/** The `data-` attribute ContextMenuTarget puts on its record element. */
export const RECORD_ATTRIBUTE = "data-context-menu-target";

/** The currently open ContextMenuTarget record element, if any. */
export function openRecordTarget(): HTMLElement | null {
  return document.querySelector<HTMLElement>(
    `[${RECORD_ATTRIBUTE}][data-state="open"]`,
  );
}

/** Focusable element representing a ContextMenuTarget record (the record itself or its primary trigger). */
export function focusableRecordTarget(
  record: HTMLElement | null,
): HTMLElement | null {
  if (!record?.isConnected) return null;
  if (record.tabIndex >= 0) return record;
  return (
    record.querySelector<HTMLElement>(
      'button:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])',
    ) ?? record
  );
}

/**
 * The window-level guard (install once per window, bubble phase): runs after
 * every handler, so a ContextMenuTarget that opened its menu has already
 * prevented the event. What is left is blank chrome (suppress) or a selection
 * outside any target.
 */
export function guardContextMenu(event: MouseEvent, dev: boolean) {
  if (event.defaultPrevented) return;
  const target = event.target instanceof Element ? event.target : null;
  const route = routeContextMenu({
    target,
    shiftKey: event.shiftKey,
    dev,
    selectionText: selectedProse(window.getSelection(), target),
  });
  if (route.kind === "selection") {
    // A window with no selection menu keeps the engine's own, for Copy.
    if (!hasSelectionMenuHandler()) return;
    event.preventDefault();
    openSelectionMenu(event, route.text);
  } else if (route.kind === "suppress") {
    event.preventDefault();
    dropPressSelection();
  }
}

/** Whether a selection menu is registered (otherwise a selection falls through to the record). */
export function hasSelectionMenuHandler() {
  return selectionHandler !== null;
}
