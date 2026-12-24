import { withoutEventReports } from "@bazhen/protocol/web";

const ESC = "\\x1b";
/** A mouse report, in the SGR encoding or X10's, each with the button's code. */
const SGR = new RegExp(`${ESC}\\[<(\\d+);\\d+;\\d+([Mm])`, "g");
const X10 = new RegExp(`${ESC}\\[M([\\s\\S])[\\s\\S]{2}`, "g");

const MOTION = 32;
const WHEEL = 64;
/** The code X10 gives every button's release; SGR marks one with a final `m` instead. */
const X10_RELEASE = 3;

const mouseReports = (data: string) => [
  ...[...data.matchAll(SGR)].map(([, code, end]) => ({ code: Number(code), isUp: end === "m" })),
  ...[...data.matchAll(X10)].map(([, button = ""]) => {
    const code = button.charCodeAt(0) - 32;
    return { code, isUp: (code & 3) === X10_RELEASE };
  }),
];

/** Whether `data` holds a key or a paste, and not only what xterm.js reports of events. */
const isTyped = (data: string) => withoutEventReports(data) !== "";

/**
 * Whether `data`, as xterm.js hands it over, is something the person did to the program on
 * purpose, which takes the lease: a key, a paste, or a mouse button pressed where the program
 * asked for the mouse. A focus report, the wheel, a release and the pointer moving are not.
 */
export const isDeliberate = (data: string): boolean =>
  isTyped(data) ||
  mouseReports(data).some(({ code, isUp }) => !isUp && (code & (MOTION | WHEEL)) === 0);

/** Whether `data` reports a mouse button or the pointer moving, and not the wheel. */
export const isButtonOrMove = (data: string): boolean =>
  !isTyped(data) && mouseReports(data).some(({ code }) => (code & WHEEL) === 0);
