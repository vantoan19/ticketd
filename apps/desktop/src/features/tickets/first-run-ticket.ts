/**
 * The folded ticket above the first-run title: a picture with its own colors,
 * the same in both themes, so it is an image and not an icon.
 */
const art = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 76 56" width="54" height="40">
  <defs>
    <linearGradient id="face" x1=".10" y1="0" x2=".89" y2="1">
      <stop stop-color="#fff"/>
      <stop offset="1" stop-color="#c7cad0"/>
    </linearGradient>
    <linearGradient id="fold" x1="0" x2="1" y1="0" y2="1">
      <stop stop-color="#9298a2"/>
      <stop offset="1" stop-color="#505766"/>
    </linearGradient>
    <filter id="shadow" x="-20%" y="-20%" width="140%" height="150%">
      <feDropShadow dy="2.8" stdDeviation="2.8" flood-color="#101010" flood-opacity=".13"/>
    </filter>
  </defs>
  <g filter="url(#shadow)">
  <g transform="rotate(-9 38 28)">
    <path d="M6 8H53L70 24V29a6 6 0 0 0 0 12v9H6V35a6 6 0 0 0 0-12Z" fill="url(#face)"/>
    <path d="M53 8v16h17Z" fill="url(#fold)"/>
    <path d="M53 24l17 14V24Z" fill="#111" opacity=".08"/>
    <path d="M23 11v37" fill="none" stroke="#747b88" stroke-dasharray="2 3" stroke-width="1.4"/>
    <path d="M6 8h47" fill="none" stroke="#fff" opacity=".84"/>
  </g>
  </g>
</svg>`;

export const firstRunTicket = `data:image/svg+xml,${encodeURIComponent(art)}`;
