// Runs before the page's own scripts in the window that takes pictures of Designs.
(() => {
  // A window nobody sees must not be heard either, and must not wait for an answer.
  window.alert = () => {};
  window.confirm = () => false;
  window.prompt = () => null;
  window.print = () => {};
  addEventListener(
    "play",
    (event) => {
      event.target.muted = true;
    },
    true,
  );
  HTMLMediaElement.prototype.play = () =>
    Promise.reject(new DOMException("Muted", "NotAllowedError"));
  const Audio = window.AudioContext;
  if (Audio)
    window.AudioContext = class extends Audio {
      constructor(options) {
        super(options);
        this.suspend();
        this.resume = () => Promise.resolve();
      }
    };

  // "drawn" only after the engine has rendered frames: a window the system does not
  // draw never gets them, and its picture is refused.
  const frame = window.requestAnimationFrame.bind(window);
  const next = () => new Promise((done) => frame(() => done()));
  let state = "loading";
  const draw = async () => {
    if (document.readyState !== "complete")
      await new Promise((done) =>
        addEventListener("load", done, { once: true }),
      );
    for (const image of document.images) image.loading = "eager";
    // Layout asks for the fonts and pictures that the first frame needs.
    await next();
    await next();
    await document.fonts.ready;
    await Promise.all(
      [...document.images].map((image) => image.decode().catch(() => {})),
    );
    await next();
    await next();
    state = document.visibilityState === "visible" ? "drawn" : "hidden";
  };
  Object.defineProperty(window, "__ticketdDrawn", {
    value: () => {
      if (state === "loading" && location.protocol !== "about:") {
        state = "drawing";
        draw();
      }
      return state;
    },
  });
})();
