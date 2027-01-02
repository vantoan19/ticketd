/** Which versions' line the person closed, on this computer. */
const KEY = "ticketd.design-line-hidden";
const MOST = 200;

function read(): string[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(value)
      ? value.filter((each) => typeof each === "string")
      : [];
  } catch {
    return [];
  }
}

export const isHidden = (versionId: string) => read().includes(versionId);

export function hideLine(versionId: string) {
  try {
    localStorage.setItem(
      KEY,
      JSON.stringify([...read(), versionId].slice(-MOST)),
    );
  } catch {
    // Without storage the line comes back next time.
  }
}
