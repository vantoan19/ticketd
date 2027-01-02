// @vitest-environment jsdom
import { useState } from "react";
import {
  act,
  cleanup,
  createEvent,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { beforeAll, afterEach, describe, expect, it, vi } from "vitest";
import { EditorView } from "@codemirror/view";
import { LazySourceEditor, MarkdownEditor } from "./MarkdownEditor";
import { readMarkdown, writeMarkdownFrom } from "./plate-markdown";
import { slashChoices, slashMayOpen } from "./slash-menu";

// Source mode's editor loads lazily (see SourceEditorLoading.test.tsx); load it
// up front so these tests can read it at once.
beforeAll(() => LazySourceEditor.preload());
vi.mock("./MermaidDiagram", () => ({
  MermaidDiagram: () => <div>Diagram preview</div>,
}));
// Counted, so a test can see how often the whole document is converted.
vi.mock("./plate-markdown", async (original) => {
  const actual = await original<typeof import("./plate-markdown")>();
  return {
    ...actual,
    readMarkdown: vi.fn(actual.readMarkdown),
    writeMarkdownFrom: vi.fn(actual.writeMarkdownFrom),
  };
});
afterEach(() => {
  cleanup();
  Reflect.deleteProperty(HTMLElement.prototype, "isContentEditable");
});
describe("Markdown draft editor", () => {
  it("returns focus to the editor when a focus request is raised (D2)", async () => {
    const onChange = vi.fn();
    const view = render(<MarkdownEditor value="Draft" onChange={onChange} />);
    const editable = screen.getByRole("textbox", {
      name: "Markdown document rich text",
    });
    expect(document.activeElement).not.toBe(editable);
    view.rerender(
      <MarkdownEditor value="Draft" onChange={onChange} focusRequest={1} />,
    );
    await waitFor(() => expect(document.activeElement).toBe(editable));
  });
  it("retains original source without emitting on mount, focus, blur or ordinary rerender", () => {
    const source =
      "###   Keep exact opening source\n\n- [x] Done\n\n3. Third\n";
    const onChange = vi.fn();
    const view = render(<MarkdownEditor value={source} onChange={onChange} />);
    const editable = screen.getByRole("textbox", {
      name: "Markdown document rich text",
    });
    fireEvent.focus(editable);
    fireEvent.blur(editable);
    view.rerender(<MarkdownEditor value={source} onChange={onChange} />);
    expect(
      screen.getByRole("textbox", { name: "Markdown document rich text" }),
    ).toBe(editable);
    expect(onChange).not.toHaveBeenCalled();
  });
  it("announces the keyboard-selected slash option while retaining focus and cancels for composition", () => {
    const onChange = vi.fn();
    render(<MarkdownEditor value="" onChange={onChange} />);
    const editable = screen.getByRole("textbox", {
      name: "Markdown document rich text",
    });
    // jsdom does not implement the browser contenteditable property Slate checks.
    Object.defineProperty(editable, "isContentEditable", { value: true });
    editable.focus();
    fireEvent.keyDown(editable, { key: "/" });
    const combo = screen.getByRole("combobox", {
      name: "Markdown document rich text",
    });
    const menu = screen.getByRole("listbox", { name: "Insert block" });
    expect(combo.getAttribute("aria-controls")).toBe(menu.id);
    expect(combo.getAttribute("aria-expanded")).toBe("true");
    expect(
      document
        .getElementById(combo.getAttribute("aria-activedescendant") ?? "")
        ?.getAttribute("aria-label"),
    ).toBe("Paragraph");
    fireEvent.keyDown(combo, { key: "ArrowDown" });
    expect(
      document
        .getElementById(combo.getAttribute("aria-activedescendant") ?? "")
        ?.getAttribute("aria-label"),
    ).toBe("Heading 1");
    expect(document.activeElement).toBe(combo);
    fireEvent.keyDown(combo, { key: "h" });
    expect(
      document
        .getElementById(combo.getAttribute("aria-activedescendant") ?? "")
        ?.getAttribute("aria-label"),
    ).toBe("Heading 1");
    fireEvent.compositionStart(combo);
    fireEvent.keyDown(combo, { key: "/", isComposing: true, keyCode: 229 });
    expect(screen.queryByRole("listbox", { name: "Insert block" })).toBeNull();
    expect(onChange).not.toHaveBeenCalled();
  });
  it("changes a code fence language without changing its source and retains unknown languages", async () => {
    const onChange = vi.fn();
    function Draft() {
      const [value, setValue] = useState(
        '```unknown-language\nconst message = "$& 日本語";\n```\n',
      );
      return (
        <MarkdownEditor
          value={value}
          onChange={(next) => {
            setValue(next);
            onChange(next);
          }}
        />
      );
    }
    render(<Draft />);
    const language = screen.getByRole("combobox", { name: "Code language" });
    expect(language).toHaveProperty("value", "unknown-language");
    fireEvent.change(language, { target: { value: "typescript" } });
    await vi.waitFor(() =>
      expect(onChange).toHaveBeenCalledWith(
        '```typescript\nconst message = "$& 日本語";\n```',
      ),
    );
    fireEvent.change(language, { target: { value: "my-dsl" } });
    await vi.waitFor(() =>
      expect(onChange).toHaveBeenLastCalledWith(
        '```my-dsl\nconst message = "$& 日本語";\n```',
      ),
    );
    const calls = onChange.mock.calls.length;
    fireEvent.change(language, { target: { value: "rust title=metadata" } });
    fireEvent.change(language, { target: { value: "```" } });
    expect(onChange).toHaveBeenCalledTimes(calls);
    expect(language).toHaveProperty("value", "my-dsl");
  });
  it("rejects foreign and malformed block drag payloads without changing the draft", async () => {
    const onChange = vi.fn();
    render(<MarkdownEditor value={"First\n\nSecond\n"} onChange={onChange} />);
    const editable = screen.getByRole("textbox", {
      name: "Markdown document rich text",
    });
    const target = screen.getByText("Second");
    const range = document.createRange();
    range.selectNodeContents(target);
    range.collapse(true);
    // jsdom has no pointer-to-caret API; the real DOM range is the drop target.
    Object.defineProperty(document, "caretRangeFromPoint", {
      configurable: true,
      value: () => range,
    });
    for (const data of [
      "0",
      '{"editorId":"another-editor","index":0}',
      '{"index":-1}',
      "not-json",
    ]) {
      const event = new MouseEvent("drop", {
        bubbles: true,
        cancelable: true,
        clientX: 10,
        clientY: 10,
      });
      Object.defineProperty(event, "dataTransfer", {
        value: { getData: () => data, types: ["application/x-ticketd-block"] },
      });
      await act(async () => {
        fireEvent(target, event);
      });
      expect(editable.textContent).toBe("FirstSecond");
      expect(onChange).not.toHaveBeenCalled();
    }
    Reflect.deleteProperty(document, "caretRangeFromPoint");
  });
  it("opens the slash menu only at the start of a block or after whitespace", () => {
    expect(slashMayOpen("")).toBe(true);
    expect(slashMayOpen("See ")).toBe(true);
    expect(slashMayOpen("See https://example.com")).toBe(false);
    expect(slashMayOpen("a")).toBe(false);
  });
  it("matches slash commands by title prefix only", () => {
    expect(slashChoices("tab").map(([type]) => type)).toEqual(["table"]);
    expect(slashChoices("ist")).toEqual([]);
    expect(slashChoices("").length).toBeGreaterThan(5);
  });
  it("keeps the slash menu open on a non-matching query and closes it on whitespace and blur (MK-05)", () => {
    render(<MarkdownEditor value="" onChange={vi.fn()} />);
    const editable = screen.getByRole("textbox", {
      name: "Markdown document rich text",
    });
    Object.defineProperty(editable, "isContentEditable", { value: true });
    editable.focus();
    const open = () => {
      fireEvent.keyDown(editable, { key: "/" });
      expect(screen.getByRole("listbox")).toBeTruthy();
    };
    open();
    fireEvent.keyDown(screen.getByRole("combobox"), { key: "t" });
    expect(screen.getByRole("listbox")).toBeTruthy();
    fireEvent.keyDown(screen.getByRole("combobox"), { key: "z" });
    // No match keeps the menu, saying so, instead of silently closing it.
    expect(screen.getByText("No matching blocks")).toBeTruthy();
    fireEvent.keyDown(screen.getByRole("combobox"), { key: " " });
    expect(screen.queryByRole("listbox")).toBeNull();
    open();
    fireEvent.blur(editable);
    expect(screen.queryByRole("listbox")).toBeNull();
    fireEvent.keyDown(editable, { key: "/" });
    expect(screen.getByRole("listbox")).toBeTruthy();
    expect(screen.queryByText("No matching blocks")).toBeNull();
  });
  it("inserts a divider from the slash menu", async () => {
    const onChange = vi.fn();
    render(<MarkdownEditor value="" onChange={onChange} />);
    const editable = screen.getByRole("textbox", {
      name: "Markdown document rich text",
    });
    Object.defineProperty(editable, "isContentEditable", { value: true });
    editable.focus();
    fireEvent.keyDown(editable, { key: "/" });
    fireEvent.click(screen.getByRole("option", { name: "Divider" }));
    await vi.waitFor(() =>
      expect(onChange).toHaveBeenCalledWith(
        expect.stringMatching(/^\s*---\s*$/),
      ),
    );
  });
  /** Mounts a controlled editor with the caret at `offset` inside the text `text`. */
  async function mountWithCaret(text: string, offset: number, doc = text) {
    const changes = vi.fn();
    function Draft() {
      const [value, setValue] = useState(doc);
      return (
        <MarkdownEditor
          value={value}
          onChange={(next) => {
            setValue(next);
            changes(next);
          }}
        />
      );
    }
    render(<Draft />);
    const editable = screen.getByRole("textbox", {
      name: "Markdown document rich text",
    });
    // jsdom has no contenteditable support; Slate asks each node whether it is editable.
    Object.defineProperty(HTMLElement.prototype, "isContentEditable", {
      configurable: true,
      get(this: HTMLElement) {
        return this.closest('[contenteditable="true"]') !== null;
      },
    });
    editable.focus();
    const range = document.createRange();
    range.setStart(screen.getByText(text).firstChild!, offset);
    range.collapse(true);
    window.getSelection()?.removeAllRanges();
    window.getSelection()?.addRange(range);
    fireEvent(document, new Event("selectionchange"));
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 150));
    });
    return { editable, changes };
  }
  it("keeps the caret inside a Quote chosen from the slash menu", async () => {
    const { editable } = await mountWithCaret("x y", 2);
    fireEvent.keyDown(editable, { key: "/" });
    fireEvent.click(screen.getByRole("option", { name: "Quote" }));
    await waitFor(() => {
      const quote = editable.querySelector("blockquote");
      expect(quote).not.toBeNull();
      const selection = window.getSelection();
      expect(selection?.rangeCount).toBe(1);
      expect(quote?.contains(selection?.anchorNode ?? null)).toBe(true);
    });
  });
  it("leaves the blocks a rich edit did not touch exactly as written", async () => {
    const untouched =
      "A [link](https://a.com/?a=1&b=2) and [w](https://x.org/Foo_(bar))  \nbreak\n\n---\n\n- one\n\n- two\n\n1. a\n1. b\n\n* star\n* bar\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\nSteps:\n- x\n- y\n\n**Run `npm test` first**";
    const { editable, changes } = await mountWithCaret(
      "Edit me",
      7,
      `${untouched}\n\nEdit me`,
    );
    expect(screen.queryByRole("note")).toBeNull();
    const event = createEvent.paste(editable);
    Object.defineProperty(event, "clipboardData", {
      value: { getData: () => " now" },
    });
    fireEvent(editable, event);
    await waitFor(() =>
      expect(changes).toHaveBeenLastCalledWith(`${untouched}\n\nEdit me now`),
    );
  });
  it("keeps the leading whitespace of pasted plain text", async () => {
    const { editable, changes } = await mountWithCaret("hello", 5);
    const paste = (text: string) => {
      const event = createEvent.paste(editable);
      Object.defineProperty(event, "clipboardData", {
        value: { getData: () => text },
      });
      fireEvent(editable, event);
    };
    paste(" world");
    await waitFor(() =>
      expect(changes).toHaveBeenLastCalledWith("hello world"),
    );
  });
  it("keeps edge whitespace of a multi-paragraph paste", async () => {
    const { editable, changes } = await mountWithCaret("hi", 2);
    const event = createEvent.paste(editable);
    Object.defineProperty(event, "clipboardData", {
      value: { getData: () => " one\n\n two " },
    });
    fireEvent(editable, event);
    await waitFor(() =>
      expect(changes).toHaveBeenLastCalledWith("hi one\n\ntwo"),
    );
  });
  it("does not let pasted edge whitespace inherit a mark", async () => {
    const { editable, changes } = await mountWithCaret("pre", 3);
    const event = createEvent.paste(editable);
    Object.defineProperty(event, "clipboardData", {
      value: { getData: () => " **b** and _i_ " },
    });
    fireEvent(editable, event);
    await waitFor(() =>
      expect(changes).toHaveBeenLastCalledWith("pre **b** and *i*"),
    );
  });
  it("enforces read-only content and hides editing controls", () => {
    render(<MarkdownEditor value="View only" onChange={vi.fn()} readOnly />);
    expect(
      screen
        .getByLabelText("Markdown document rich text")
        .getAttribute("contenteditable"),
    ).toBe("false");
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  });

  it("accepts an explicit controlled reset without treating it as a user edit", async () => {
    const onChange = vi.fn();
    const view = render(
      <MarkdownEditor value="Original draft" onChange={onChange} />,
    );
    view.rerender(
      <MarkdownEditor value="Resolved external content" onChange={onChange} />,
    );
    await screen.findByText("Resolved external content");
    expect(onChange).not.toHaveBeenCalled();
  });
  it("locks and unlocks an already-mounted document during submission", () => {
    const onChange = vi.fn();
    const view = render(
      <MarkdownEditor value="Pending note" onChange={onChange} />,
    );
    view.rerender(
      <MarkdownEditor value="Pending note" onChange={onChange} readOnly />,
    );
    expect(
      screen
        .getByLabelText("Markdown document rich text")
        .getAttribute("contenteditable"),
    ).toBe("false");
    view.rerender(<MarkdownEditor value="Pending note" onChange={onChange} />);
    expect(
      screen
        .getByLabelText("Markdown document rich text")
        .getAttribute("contenteditable"),
    ).toBe("true");
    expect(onChange).not.toHaveBeenCalled();
  });
  it("gives an empty numbered item an editable text position", () => {
    render(<MarkdownEditor value={"1. First\n2.\n"} onChange={vi.fn()} />);
    const [, empty] = screen.getAllByRole("listitem");
    expect(empty?.querySelector("[data-slate-zero-width]")).toBeTruthy();
  });

  it("shows ordered-list starts and link destinations in the rich document", () => {
    render(
      <MarkdownEditor
        value={'3. Third\n\n[Example](https://example.com "Title")\n'}
        onChange={vi.fn()}
      />,
    );
    expect(screen.getByRole("list").getAttribute("start")).toBe("3");
    expect(
      screen.getByRole("link", { name: "Example" }).getAttribute("href"),
    ).toBe("https://example.com");
  });
});

describe("Editor chrome", () => {
  it("keeps a quick composer's controls in one place and shows no toolbar on focus (DS-02)", () => {
    const { container } = render(
      <MarkdownEditor value="text" onChange={vi.fn()} />,
    );
    const editable = screen.getByRole("textbox", {
      name: "Markdown document rich text",
    });
    const controls = container.querySelector(".editor-controls");
    const names = () =>
      within(controls as HTMLElement)
        .getAllByRole("button")
        .map((button) => button.getAttribute("aria-label"));
    expect(names()).toEqual(["Insert attachment", "Edit Markdown source"]);
    fireEvent.focus(editable);
    expect(container.querySelector(".editor-controls")).toBe(controls);
    expect(names()).toEqual(["Insert attachment", "Edit Markdown source"]);
    expect(screen.queryByRole("button", { name: "Bold" })).toBeNull();
    fireEvent.blur(editable);
    expect(container.querySelector(".editor-controls")).toBe(controls);
  });
  it("puts an editing session's formatting into the row its page reserves (P16)", () => {
    const host = document.createElement("div");
    document.body.append(host);
    const { container } = render(
      <MarkdownEditor
        value="text"
        onChange={vi.fn()}
        chrome="session"
        chromeHost={host}
      />,
    );
    // Nothing is inserted above the text: the row lives in the host.
    expect(container.querySelector(".editor-controls")).toBeNull();
    const names = within(host)
      .getAllByRole("button")
      .map((button) => button.getAttribute("aria-label"));
    expect(names).toEqual([
      "Bold",
      "Italic",
      "Bullet list",
      "Checklist",
      "Link",
      "Insert attachment",
      "More formatting",
      "Edit Markdown source",
    ]);
    const down = createEvent.mouseDown(
      within(host).getByRole("button", { name: "Link" }),
    );
    fireEvent(within(host).getByRole("button", { name: "Link" }), down);
    expect(down.defaultPrevented).toBe(true);
    host.remove();
  });
  it.each(["session", "floating"] as const)(
    "hides Insert attachment in %s controls when the host provides it",
    async (chrome) => {
      render(
        <MarkdownEditor
          value="text"
          onChange={vi.fn()}
          chrome={chrome}
          showAttachmentButton={false}
        />,
      );
      expect(
        screen.queryByRole("button", { name: "Insert attachment" }),
      ).toBeNull();
      fireEvent.keyDown(
        screen.getByRole("button", { name: "More formatting" }),
        { key: "Enter" },
      );
      const menu = await screen.findByRole("menu");
      expect(
        within(menu).queryByRole("menuitem", { name: "Insert attachment" }),
      ).toBeNull();
    },
  );
  it("says in one caption why source editing is needed (DS-03)", () => {
    render(<MarkdownEditor value="<aside>raw</aside>" onChange={vi.fn()} />);
    expect(screen.getByRole("note").textContent).toBe(
      "Source editing · has raw HTML",
    );
    expect(
      screen.queryByRole("button", { name: "Edit Markdown source" }),
    ).toBeNull();
  });
  it("shows the placeholder only while the editor is empty (K10)", async () => {
    const Harness = () => {
      const [value, setValue] = useState("");
      return (
        <MarkdownEditor
          value={value}
          onChange={setValue}
          placeholder="Write a thought…"
        />
      );
    };
    render(<Harness />);
    const editable = screen.getByRole("textbox", {
      name: "Markdown document rich text",
    });
    Object.defineProperty(editable, "isContentEditable", { value: true });
    await waitFor(() => expect(editable.hasAttribute("data-empty")).toBe(true));
    expect(editable.style.getPropertyValue("--editor-placeholder")).toBe(
      '"Write a thought…"',
    );
    // The hint is never text inside the editable, so native input cannot keep or save it.
    expect(editable.textContent).not.toContain("Write a thought");
    editable.focus();
    fireEvent(
      editable,
      createEvent.paste(editable, {
        clipboardData: { getData: () => "Checkout idea for retries\n" },
      }),
    );
    await waitFor(() =>
      expect(editable.textContent).toContain("Checkout idea for retries"),
    );
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(editable.hasAttribute("data-empty")).toBe(false);
  });
  it("hides the placeholder beside content that has no text (K10)", async () => {
    const view = render(
      <MarkdownEditor
        value="---"
        onChange={vi.fn()}
        placeholder="Write a thought…"
      />,
    );
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(view.container.querySelector("[data-empty]")).toBeNull();
  });
});

it("names the editable diagram source when its Source opens", () => {
  render(
    <MarkdownEditor value={"```mermaid\ngraph LR\n```\n"} onChange={vi.fn()} />,
  );
  const label = { name: "Mermaid source" };
  expect(screen.queryByRole("textbox", label)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /^Source/ }));
  expect(screen.getByRole("textbox", label).textContent).toContain("graph LR");
});

describe("Save cadence", () => {
  /** Types into the rich text the way a paste does: one edit, no blur. */
  async function typeRich(text: string) {
    const editable = screen.getByRole("textbox", {
      name: "Markdown document rich text",
    });
    Object.defineProperty(editable, "isContentEditable", {
      configurable: true,
      value: true,
    });
    editable.focus();
    await act(async () => {
      fireEvent(
        editable,
        createEvent.paste(editable, { clipboardData: { getData: () => text } }),
      );
    });
    return editable;
  }
  function Controlled({
    initial,
    onChange,
    onEscape,
  }: {
    initial: string;
    onChange: (markdown: string) => void;
    onEscape?: () => void;
  }) {
    const [value, setValue] = useState(initial);
    return (
      <MarkdownEditor
        value={value}
        onChange={(next) => {
          setValue(next);
          onChange(next);
        }}
        {...(onEscape && { onEscape })}
      />
    );
  }

  it("converts the document only inside readMarkdown when it mounts", () => {
    vi.mocked(readMarkdown).mockClear();
    vi.mocked(writeMarkdownFrom).mockClear();
    render(<MarkdownEditor value={"# Title\n\nText"} onChange={vi.fn()} />);
    expect(readMarkdown).toHaveBeenCalledTimes(1);
    expect(writeMarkdownFrom).not.toHaveBeenCalled();
  });

  it("reports rich edits once the editor is idle, converting the document once", async () => {
    const onChange = vi.fn();
    render(<Controlled initial="Start" onChange={onChange} />);
    vi.mocked(writeMarkdownFrom).mockClear();
    await typeRich("one");
    await typeRich(" two");
    await typeRich(" three");
    expect(onChange).not.toHaveBeenCalled();
    expect(writeMarkdownFrom).not.toHaveBeenCalled();
    await waitFor(() => expect(onChange).toHaveBeenCalledTimes(1));
    expect(onChange.mock.calls[0]?.[0]).toContain("one two three");
    expect(writeMarkdownFrom).toHaveBeenCalledTimes(1);
  });

  it.each([
    ["blur", () => fireEvent.blur(document.activeElement ?? document.body)],
    [
      "Escape",
      () =>
        fireEvent.keyDown(document.activeElement ?? document.body, {
          key: "Escape",
        }),
    ],
    [
      "a Ctrl+Enter shortcut",
      () =>
        fireEvent.keyDown(document.activeElement ?? document.body, {
          key: "Enter",
          ctrlKey: true,
        }),
    ],
    [
      "window close",
      () => window.dispatchEvent(new Event("ticketd:window-closing")),
    ],
    ["page unload", () => window.dispatchEvent(new Event("beforeunload"))],
  ])("reports pending rich edits at once on %s", async (_, trigger) => {
    const onChange = vi.fn();
    const onEscape = vi.fn();
    render(
      <Controlled initial="Start" onChange={onChange} onEscape={onEscape} />,
    );
    await typeRich(" now");
    expect(onChange).not.toHaveBeenCalled();
    trigger();
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange.mock.calls[0]?.[0]).toContain("now");
    // Escape finishes editing only after the host has the text.
    if (onEscape.mock.calls.length)
      expect(onChange.mock.invocationCallOrder[0]).toBeLessThan(
        onEscape.mock.invocationCallOrder[0] ?? 0,
      );
  });

  it("reports pending rich edits when it unmounts", async () => {
    const onChange = vi.fn();
    const view = render(<MarkdownEditor value="Start" onChange={onChange} />);
    await typeRich(" now");
    expect(onChange).not.toHaveBeenCalled();
    view.unmount();
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange.mock.calls[0]?.[0]).toContain("now");
  });

  it("passes source typing through without converting the document until idle", async () => {
    const onChange = vi.fn();
    render(<Controlled initial="<aside>raw</aside>" onChange={onChange} />);
    const source = screen.getByRole("textbox", {
      name: "Markdown document source",
    });
    const view = EditorView.findFromDOM(source);
    vi.mocked(readMarkdown).mockClear();
    vi.mocked(writeMarkdownFrom).mockClear();
    for (const letter of ["a", "b", "c"])
      act(() => {
        view?.dispatch({
          changes: { from: view.state.doc.length, insert: letter },
          userEvent: "input.type",
        });
      });
    expect(onChange.mock.calls.map(([text]) => text as string)).toEqual([
      "<aside>raw</aside>a",
      "<aside>raw</aside>ab",
      "<aside>raw</aside>abc",
    ]);
    expect(readMarkdown).not.toHaveBeenCalled();
    expect(writeMarkdownFrom).not.toHaveBeenCalled();
    await waitFor(() => expect(readMarkdown).toHaveBeenCalledTimes(1));
  });

  it("shows source edits in the rich text on switching back before the editor is idle", async () => {
    render(<Controlled initial="Plain" onChange={vi.fn()} />);
    fireEvent.click(
      screen.getByRole("button", { name: "Edit Markdown source" }),
    );
    const source = await screen.findByRole("textbox", {
      name: "Markdown document source",
    });
    act(() => {
      const view = EditorView.findFromDOM(source);
      view?.dispatch({
        changes: { from: view.state.doc.length, insert: " more" },
        userEvent: "input.type",
      });
    });
    fireEvent.click(screen.getByRole("button", { name: "Use rich editor" }));
    expect(
      screen.getByRole("textbox", { name: "Markdown document rich text" })
        .textContent,
    ).toBe("Plain more");
  });

  it("applies a typed address via Apply in the Link popover footer", async () => {
    window.ResizeObserver ??= class {
      observe() {}
      unobserve() {}
      disconnect() {}
    };
    Element.prototype.scrollIntoView ??= () => {};
    const onChange = vi.fn();
    render(
      <MarkdownEditor value="Plain" onChange={onChange} chrome="session" />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Link" }));
    const dialog = await screen.findByRole("dialog", { name: "Link" });
    const footer = dialog.querySelector('[data-slot="popover-footer"]');
    expect(footer?.getAttribute("data-variant")).toBe("actions");

    const apply = within(dialog).getByRole("button", { name: "Apply" });
    expect(
      footer
        ?.querySelector('[data-slot="popover-footer-trailing"]')
        ?.contains(apply),
    ).toBe(true);
    expect(apply).toHaveProperty("disabled", true);

    fireEvent.change(within(dialog).getByLabelText("Or link an address"), {
      target: { value: "https://example.com" },
    });
    expect(apply).toHaveProperty("disabled", false);
    fireEvent.click(apply);
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "Link" })).toBeNull(),
    );
  });

  it("opens the compact Selection formatting bubble with a divider before Link when text is selected", async () => {
    render(
      <MarkdownEditor
        value="Hello world"
        chrome="compact"
        onChange={vi.fn()}
      />,
    );
    const editable = screen.getByRole("textbox", {
      name: "Markdown document rich text",
    });
    Object.defineProperty(HTMLElement.prototype, "isContentEditable", {
      configurable: true,
      get(this: HTMLElement) {
        return this.closest('[contenteditable="true"]') !== null;
      },
    });
    editable.focus();
    const textNode = screen.getByText("Hello world").firstChild!;
    act(() => {
      const range = document.createRange();
      range.setStart(textNode, 0);
      range.setEnd(textNode, 5);
      const selection = window.getSelection();
      selection?.removeAllRanges();
      selection?.addRange(range);
      fireEvent(document, new Event("selectionchange"));
    });
    const toolbar = await screen.findByRole("toolbar", {
      name: "Selection formatting",
    });
    for (const label of ["Bold", "Italic", "Strikethrough", "Inline code"]) {
      const button = within(toolbar).getByRole("button", { name: label });
      expect(button.getAttribute("data-size")).toBe("icon-compact");
    }
    expect(within(toolbar).getByRole("button", { name: "Link" })).toBeTruthy();
    expect(toolbar.querySelectorAll('[data-slot="bar-divider"]')).toHaveLength(
      1,
    );
  });
});
