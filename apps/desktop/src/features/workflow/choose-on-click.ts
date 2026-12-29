/** For a radio that saves at once: arrows only move the focus, Space or a click chooses. */
export const chooseOnClick = (event: { preventDefault(): void }) =>
  event.preventDefault();
