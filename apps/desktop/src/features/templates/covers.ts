// The eight built-in templates' covers, drawn as in the approved design (v9).
// Static art: paths and stop places in a 12 x 6 drawing.

export type CoverStop = {
  x: number;
  y: number;
  who: "you" | "agent" | "none";
  face?: string;
  done?: boolean;
  /** How far along the line this stop is, 0 to 1. */
  at: number;
};

export type CoverArt = {
  line: string;
  /** Ways that join or leave the line, drawn faintly under it. */
  branches?: string[];
  thingAt: string;
  thing: string;
  stops: CoverStop[];
};

export const COVER_ART: Record<string, CoverArt> = {
  "software-development": {
    line: "M1.1 2.1H2.95A.9 .9 0 0 1 3.85 3A.9 .9 0 0 0 4.75 3.9H9.4",
    thingAt: "translate(7.4 1.17) scale(.0333)",
    thing:
      '<rect x="4" y="10" width="112" height="88" rx="9" class="p"></rect><path d="M4 29H116" class="l"></path><circle cx="15" cy="19.5" r="2.4" class="s"></circle><circle cx="24" cy="19.5" r="2.4" class="s"></circle><circle cx="33" cy="19.5" r="2.4" class="s"></circle><rect x="16" y="42" width="32" height="5" rx="2.5" class="s"></rect><rect x="16" y="54" width="24" height="5" rx="2.5" class="s"></rect><rect x="16" y="66" width="30" height="5" rx="2.5" class="s"></rect><rect x="16" y="78" width="20" height="5" rx="2.5" class="s"></rect><rect x="56" y="21" width="50" height="50" rx="7" class="p"></rect><rect x="62" y="28" width="38" height="13" rx="4" class="i"></rect><rect x="66" y="49" width="28" height="5" rx="2.5" class="s"></rect><rect x="66" y="59" width="20" height="5" rx="2.5" class="s"></rect>',
    stops: [
      { x: 9.167, y: 35.0, who: "you", at: 0 },
      { x: 22.917, y: 35.0, who: "agent", face: "owl", at: 0.177 },
      { x: 41.25, y: 65.0, who: "agent", face: "whale", at: 0.523 },
      { x: 54.583, y: 65.0, who: "agent", face: "cat", at: 0.6945 },
      { x: 91.25, y: 76.667, who: "you", done: true, at: 1 },
    ],
  },
  "frontend-development": {
    line: "M1.25 4.15C2.1 4.15 2.1 1.85 2.95 1.85S3.8 4.15 4.65 4.15S5.5 1.85 6.35 1.85S7.4 3 9.4 3",
    thingAt: "translate(7.4 1.17) scale(.0333)",
    thing:
      '<rect x="10" y="12" width="52" height="88" rx="11" class="d"></rect><rect x="38" y="3" width="58" height="104" rx="12" class="p"></rect><rect x="59" y="10" width="16" height="5" rx="2.5" class="s"></rect><rect x="47" y="23" width="40" height="34" rx="6" class="s"></rect><path d="M47 51L60 38L70 47L77 41L87 51V52A5 5 0 0 1 82 57H52A5 5 0 0 1 47 52Z" class="i"></path><rect x="47" y="65" width="40" height="5" rx="2.5" class="s"></rect><rect x="47" y="76" width="28" height="5" rx="2.5" class="s"></rect>',
    stops: [
      { x: 10.417, y: 69.167, who: "you", at: 0 },
      { x: 24.583, y: 30.833, who: "agent", face: "fox", at: 0.2437 },
      { x: 38.75, y: 69.167, who: "agent", face: "whale", at: 0.4875 },
      { x: 52.917, y: 30.833, who: "agent", face: "cat", at: 0.7312 },
      { x: 91.25, y: 76.667, who: "you", done: true, at: 1 },
    ],
  },
  devops: {
    line: "M1.35 4.8H1.95A.55 .55 0 0 0 2.5 4.25A.5 .5 0 0 1 3 3.75H4.25A.55 .55 0 0 0 4.8 3.2A.5 .5 0 0 1 5.3 2.7H9.4",
    thingAt: "translate(7.4 1.17) scale(.0333)",
    thing:
      '<rect x="14" y="36" width="92" height="67" rx="6" class="p"></rect><rect x="6" y="16" width="108" height="24" rx="6" class="p"></rect><path d="M51 16H69V56L60 49L51 56Z" class="i"></path><rect x="24" y="66" width="34" height="24" rx="4" class="l"></rect><rect x="31" y="73" width="20" height="5" rx="2.5" class="s"></rect><rect x="31" y="81" width="12" height="5" rx="2.5" class="s"></rect>',
    stops: [
      { x: 11.25, y: 80.0, who: "you", at: 0 },
      { x: 30.417, y: 62.5, who: "agent", face: "whale", at: 0.3135 },
      { x: 49.583, y: 45.0, who: "agent", face: "cat", at: 0.627 },
      { x: 91.25, y: 76.667, who: "you", done: true, at: 1 },
    ],
  },
  "product-manager": {
    line: "M1.35 3H9.4",
    branches: [
      "M1.95 -.3C1.95 1.7 2.65 3 3.95 3",
      "M3.95 -.3V3",
      "M5.95 -.3C5.95 1.7 5.25 3 3.95 3",
      "M1.95 6.3C1.95 4.3 2.65 3 3.95 3",
      "M3.95 6.3V3",
      "M5.95 6.3C5.95 4.3 5.25 3 3.95 3",
    ],
    thingAt: "translate(7.4 1.17) scale(.0333)",
    thing:
      '<path d="M17 5H69A13 13 0 0 1 82 18V32A13 13 0 0 1 69 45H30L17 57V45A13 13 0 0 1 4 32V18A13 13 0 0 1 17 5Z" class="p"></path><rect x="18" y="18" width="48" height="5" rx="2.5" class="s"></rect><rect x="18" y="29" width="30" height="5" rx="2.5" class="s"></rect><path d="M47 58H103A13 13 0 0 1 116 71V83A13 13 0 0 1 103 96H47A13 13 0 0 1 34 83V71A13 13 0 0 1 47 58Z" class="i"></path><rect x="48" y="70" width="50" height="5" rx="2.5" class="c"></rect><rect x="48" y="81" width="28" height="5" rx="2.5" class="c"></rect>',
    stops: [
      { x: 11.25, y: 50.0, who: "you", at: 0 },
      { x: 32.917, y: 50.0, who: "agent", face: "owl", at: 0.323 },
      { x: 51.667, y: 50.0, who: "agent", face: "cat", at: 0.6025 },
      { x: 91.25, y: 76.667, who: "you", done: true, at: 1 },
    ],
  },
  qa: {
    line: "M1.35 3.8H5.05A1 1 0 0 0 6.05 2.8V2.5A.95 .95 0 0 0 5.1 1.55H4.65A.95 .95 0 0 0 3.7 2.5V2.8A1 1 0 0 0 4.7 3.8H9.4",
    thingAt: "translate(7.4 1.17) scale(.0333)",
    thing:
      '<path d="M82 76L101 95" class="h"></path><circle cx="54" cy="47" r="38" class="p"></circle><path d="M43 43L32 37M42 53H29M44 62L34 70M65 43L76 37M66 53H79M64 62L74 70" class="l"></path><ellipse cx="54" cy="54" rx="12" ry="15" class="i"></ellipse><circle cx="54" cy="37" r="7" class="i"></circle><path d="M54 45V67" class="w"></path>',
    stops: [
      { x: 11.25, y: 63.333, who: "you", at: 0 },
      { x: 30.833, y: 63.333, who: "agent", face: "ghost", at: 0.1507 },
      { x: 50.417, y: 63.333, who: "agent", face: "cat", at: 0.785 },
      { x: 91.25, y: 76.667, who: "you", done: true, at: 1 },
    ],
  },
  "ui-designer": {
    line: "M1.1 3C1.3 .9 3.6 .5 3.4 2.2S1.4 4.4 2.1 4.9S4.1 3.6 3.6 2.6S1.8 1.4 2.1 2.5S3.3 4.6 3.9 4.1S3.9 3 4.7 3H9.4",
    thingAt: "translate(7.4 1.17) scale(.0333)",
    thing:
      '<rect x="14" y="13" width="92" height="80" rx="2" class="p"></rect><circle cx="42" cy="40" r="12" class="i"></circle><path d="M15 92L48 60L66 76L82 62L105 84V92Z" class="s"></path><rect x="8" y="7" width="12" height="12" rx="3" class="p"></rect><rect x="100" y="7" width="12" height="12" rx="3" class="p"></rect><rect x="8" y="87" width="12" height="12" rx="3" class="p"></rect><rect x="100" y="87" width="12" height="12" rx="3" class="p"></rect>',
    stops: [
      { x: 9.167, y: 50.0, who: "you", at: 0 },
      { x: 39.167, y: 50.0, who: "agent", face: "fox", at: 0.7873 },
      { x: 53.75, y: 50.0, who: "agent", face: "cat", at: 0.8665 },
      { x: 91.25, y: 76.667, who: "you", done: true, at: 1 },
    ],
  },
  copywriter: {
    line: "M1.25 3.7H3.3C4.7 3.7 5.1 1.6 3.9 1.6S3.1 3.7 4.7 3.7S6.3 1.8 5.4 1.8S4.7 3.7 5.9 3.7H9.4",
    thingAt: "translate(7.4 1.17) scale(.0333)",
    thing:
      '<rect x="20" y="3" width="82" height="104" rx="9" class="p"></rect><rect x="32" y="16" width="46" height="8" rx="4" class="i"></rect><rect x="32" y="32" width="58" height="30" rx="5" class="s"></rect><rect x="32" y="71" width="58" height="5" rx="2.5" class="s"></rect><rect x="32" y="82" width="48" height="5" rx="2.5" class="s"></rect><rect x="32" y="93" width="30" height="5" rx="2.5" class="s"></rect>',
    stops: [
      { x: 10.417, y: 61.667, who: "you", at: 0 },
      { x: 25.833, y: 61.667, who: "agent", face: "fox", at: 0.1027 },
      { x: 54.167, y: 61.667, who: "agent", face: "cat", at: 0.839 },
      { x: 91.25, y: 76.667, who: "you", done: true, at: 1 },
    ],
  },
  marketer: {
    line: "M1.1 3H9.4",
    branches: [
      "M4.8 3C6.4 3 5.8 1.5 7.4 1.5H9.4",
      "M4.8 3C6.4 3 5.8 4.5 7.4 4.5H9.4",
    ],
    thingAt: "translate(7.4 1.17) scale(.0333)",
    thing:
      '<path d="M25 62L32 94H46L40 66" class="p"></path><path d="M16 40H32L78 16V88L32 64H16A10 10 0 0 1 6 54V50A10 10 0 0 1 16 40Z" class="p"></path><path d="M32 40V64" class="l"></path><path d="M78 14V90" class="h"></path><path d="M91 40A17 17 0 0 1 91 64M100 28A33 33 0 0 1 100 76" class="l3"></path>',
    stops: [
      { x: 9.167, y: 50.0, who: "you", at: 0 },
      { x: 24.583, y: 50.0, who: "agent", face: "fox", at: 0.223 },
      { x: 40.0, y: 50.0, who: "agent", face: "cat", at: 0.4457 },
      { x: 91.25, y: 76.667, who: "you", done: true, at: 1 },
    ],
  },
};
