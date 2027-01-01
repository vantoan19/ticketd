// @vitest-environment jsdom
/**
 * ticketd's script for the screens of an imported canvas, as the preview serves it
 * in place of the `support.js` a screen asks for.
 */
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";

const RUNTIME = readFileSync(
  resolve(
    __dirname,
    "../../../../../../crates/ticketd-core/src/artifacts/design/claude/dc-runtime.js",
  ),
  "utf8",
);

type Seen = { holes: Set<string>; elements: Set<string> };
const page = window as unknown as { DCLogic?: unknown; __dcUnknown: Seen };

/** Load a screen and run the script, as the page does once it has been read. */
function open(markup: string, component: string) {
  document.body.innerHTML = `<x-dc>${markup}</x-dc>`;
  const script = document.createElement("script");
  script.type = "text/x-dc";
  script.setAttribute("data-dc-script", "");
  script.textContent = component;
  document.body.append(script);
  new Function(RUNTIME)();
}

afterEach(() => {
  delete page.DCLogic;
  document.head.innerHTML = "";
  document.body.innerHTML = "";
});

const COMPONENT = `
class Component extends DCLogic {
  state = { dark: false, items: ["Bag", "Pay"] };
  renderVals() {
    return {
      theme: this.state.dark ? "dark" : "light",
      yes: true,
      items: this.state.items.map((name) => ({ name })),
      empty: false,
      toggle: () => this.setState({ dark: !this.state.dark }),
      hold: (element) => { element.dataset.held = "yes"; },
    };
  }
}`;

describe("a screen of an imported canvas", () => {
  it("fills its holes, runs its events and draws again", async () => {
    open(
      `<helmet><style>body{margin:0}</style></helmet>
       <main class="app {{theme}}" data-theme="{{theme}}" ref="{{hold}}">
         <button onClick="{{toggle}}" aria-pressed="{{empty}}">Dark</button>
         <input disabled="{{empty}}" required="{{yes}}">
         <p>Theme {{theme}}</p>
         <sc-for list="{{items}}" as="item"><li>{{item.name}}</li></sc-for>
         <sc-if value="{{empty}}"><em>Nothing yet</em></sc-if>
       </main>`,
      COMPONENT,
    );
    const main = document.querySelector("main")!;
    expect(document.querySelector("x-dc")).toBeNull();
    expect(document.head.textContent).toContain("body{margin:0}");
    expect(main.dataset.held).toBe("yes");
    expect(main.querySelector("p")!.textContent).toBe("Theme light");
    expect(
      [...main.querySelectorAll("li")].map((each) => each.textContent),
    ).toEqual(["Bag", "Pay"]);
    expect(main.querySelector("em")).toBeNull();
    const input = main.querySelector("input")!;
    expect(input.hasAttribute("disabled")).toBe(false);
    expect(input.hasAttribute("required")).toBe(true);

    const button = main.querySelector("button")!;
    button.click();
    await vi.waitFor(() => expect(main.className).toBe("app dark"));
    expect(main.querySelector("p")!.textContent).toBe("Theme dark");
    // Kept, not made anew, so focus and scrolling survive.
    expect(main.querySelector("button")).toBe(button);
  });

  it("leaves what it does not know empty, counts it, and boxes a component by name", () => {
    open(
      `<p>Total {{total}}</p>
       <sc-teleport><p>Lost</p></sc-teleport>
       <x-import component-from-global-scope="Shop.Icon" name="cart"></x-import>
       <x-import component-from-global-scope="Shop.Button">Pay now</x-import>`,
      "class Component extends DCLogic { renderVals() { return {}; } }",
    );
    expect(document.querySelector("p")!.textContent).toBe("Total ");
    expect(document.body.textContent).not.toContain("Lost");
    expect([...page.__dcUnknown.holes]).toEqual(["total"]);
    expect([...page.__dcUnknown.elements]).toEqual(["sc-teleport"]);
    const [icon, button] = document.querySelectorAll("[data-dc-component]");
    expect(icon!.textContent).toBe("Icon");
    expect(icon!.getAttribute("title")).toBe("Shop.Icon");
    expect(button!.textContent).toBe("Pay now");
  });

  it("still opens when the screen's own code fails", () => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    open("<p>Pay {{total}}</p>", "class Component extends {");
    expect(document.querySelector("p")!.textContent).toBe("Pay ");
    expect(logged).toHaveBeenCalled();
    logged.mockRestore();
  });
});
