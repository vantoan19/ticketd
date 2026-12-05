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
