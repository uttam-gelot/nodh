import { useId } from "react";

const TAG =
  "M52.6 17.1 Q60 12 67.4 17.1 L98.5 38 Q106 43 106 49 V102 a8 8 0 0 1 -8 8 H22 a8 8 0 0 1 -8 -8 V49 Q14 43 21.5 38 Z M52.5 33 a7.5 7.5 0 1 0 15 0 a7.5 7.5 0 1 0 -15 0 Z";
const STEM = "M43 97 V73";
const ARCH = "M43 73 a17 17 0 0 1 34 0 V93";
const ARROW = "M67 87 L77 97 L87 87";

/** "nodh" in Outfit 500, outlined, in the lockup's coordinates (assets/brand/nodh-logo.svg). */
const WORDMARK =
  "M154.19 96.05V65.58Q154.19 60.3 150.84 56.89Q147.48 53.48 142.23 53.48Q138.65 53.48 135.92 55.02Q133.18 56.56 131.64 59.31Q130.1 62.06 130.1 65.58L125.37 62.94Q125.37 56.89 128.01 52.21Q130.65 47.54 135.31 44.84Q139.98 42.15 145.87 42.15Q151.77 42.15 156.39 45.17Q161.01 48.2 163.65 52.98Q166.29 57.77 166.29 62.94V96.05ZM118 96.05V43.25H130.1V96.05ZM200.61 97.15Q192.91 97.15 186.64 93.47Q180.37 89.78 176.69 83.51Q173 77.24 173 69.54Q173 61.84 176.69 55.68Q180.37 49.52 186.64 45.83Q192.91 42.15 200.61 42.15Q208.42 42.15 214.69 45.78Q220.96 49.41 224.64 55.62Q228.33 61.84 228.33 69.54Q228.33 77.24 224.64 83.51Q220.96 89.78 214.69 93.47Q208.42 97.15 200.61 97.15ZM200.61 85.49Q205.12 85.49 208.58 83.45Q212.05 81.42 213.98 77.79Q215.9 74.16 215.9 69.54Q215.9 64.92 213.92 61.4Q211.94 57.88 208.53 55.84Q205.12 53.81 200.61 53.81Q196.21 53.81 192.75 55.84Q189.28 57.88 187.36 61.4Q185.43 64.92 185.43 69.54Q185.43 74.16 187.36 77.79Q189.28 81.42 192.75 83.45Q196.21 85.49 200.61 85.49ZM258.25 97.15Q251.1 97.15 245.33 93.52Q239.56 89.9 236.2 83.68Q232.84 77.46 232.84 69.74Q232.84 61.9 236.19 55.71Q239.55 49.52 245.3 45.83Q251.06 42.15 258.25 42.15Q264.3 42.15 268.98 44.73Q273.65 47.32 276.4 51.83Q279.15 56.34 279.15 62.06V77.24Q279.15 82.96 276.45 87.47Q273.76 91.98 269.03 94.56Q264.3 97.15 258.25 97.15ZM260.23 85.71Q264.74 85.71 268.08 83.66Q271.42 81.6 273.31 77.99Q275.19 74.38 275.19 69.65Q275.19 64.88 273.3 61.28Q271.4 57.68 268.07 55.64Q264.74 53.59 260.28 53.59Q255.83 53.59 252.48 55.65Q249.14 57.7 247.2 61.32Q245.27 64.93 245.27 69.65Q245.27 74.38 247.19 78.01Q249.1 81.63 252.49 83.67Q255.88 85.71 260.23 85.71ZM286.52 96.05H274.42V81.86L276.51 68.99L274.42 56.23V16.85H286.52ZM333.93 96.05V65.58Q333.93 60.3 330.57 56.89Q327.22 53.48 321.97 53.48Q318.39 53.48 315.66 55.02Q312.92 56.56 311.38 59.31Q309.84 62.06 309.84 65.58L305.11 62.94Q305.11 56.89 307.75 52.21Q310.39 47.54 315.05 44.84Q319.72 42.15 325.61 42.15Q331.51 42.15 336.13 44.79Q340.75 47.43 343.39 52.1Q346.03 56.78 346.03 62.94V96.05ZM297.74 96.05V16.85H309.84V96.05Z";

/**
 * Lockup geometry from assets/brand/nodh-logo.svg: the mark is 96 x 102 units, then a
 * 22-unit gap, then a 228-unit wordmark on the same 102-unit height. Rendering both
 * pieces at one height keeps the wordmark on the lockup's baseline.
 */
const LOCKUP_HEIGHT = 102;
const MARK_WIDTH = 96;
const WORDMARK_X = 118;
const WORDMARK_WIDTH = 228;

type SizeProps = { height: number; className?: string };

/**
 * The Nodh mark, drawn inline so it stays sharp at any size and needs no asset request.
 * The n is cut out of the tag, so the surface behind it shows through in any theme.
 * The tag takes `--brand-tag`; the stem stays brand sand.
 * Master copy: assets/brand/nodh-mark-cutout.svg.
 */
export function NodhMark({ height, className }: SizeProps) {
  const maskId = useId();
  return (
    <svg
      className={className}
      width={(height * MARK_WIDTH) / LOCKUP_HEIGHT}
      height={height}
      viewBox={`12 10 ${MARK_WIDTH} ${LOCKUP_HEIGHT}`}
      aria-hidden="true"
      focusable="false"
    >
      <mask id={maskId} maskUnits="userSpaceOnUse" x="0" y="0" width="120" height="120">
        <rect width="120" height="120" fill="#fff" />
        <g fill="none" stroke="#000" strokeWidth={12}>
          <path d={STEM} strokeLinecap="round" />
          <path d={ARCH} />
          <path d={ARROW} strokeWidth={10} strokeLinecap="round" strokeLinejoin="round" />
        </g>
      </mask>
      <path fillRule="evenodd" d={TAG} fill="var(--brand-tag)" mask={`url(#${maskId})`} />
      <path
        d={STEM}
        fill="none"
        stroke="var(--brand-secondary)"
        strokeWidth={12}
        strokeLinecap="round"
      />
    </svg>
  );
}

/** The outlined "nodh" wordmark in `currentColor`, sized to sit beside a mark of the same height. */
export function NodhWordmark({ height, className }: SizeProps) {
  return (
    <svg
      className={className}
      width={(height * WORDMARK_WIDTH) / LOCKUP_HEIGHT}
      height={height}
      viewBox={`${WORDMARK_X} 0 ${WORDMARK_WIDTH} ${LOCKUP_HEIGHT}`}
      aria-hidden="true"
      focusable="false"
    >
      <path d={WORDMARK} fill="currentColor" />
    </svg>
  );
}
