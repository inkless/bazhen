import { render } from "mermaid";
import {
  type Answer,
  type Ask,
  LEAST_OF_ITS_SIZE,
  type Look,
  MOST_EDGES,
  MOST_PICTURE,
  MOST_TEXT,
  MOST_WORDS,
  READY,
} from "./drawing-says.ts";

/** Mermaid turns a chart from top to bottom only for a place narrower than 640. */
const TURNS_AT = 639;
/** A dash as the check on a picture takes it, or longer. */
const PLAIN_DASH = /^(?:0|0?\.[5-9]\d*|[1-9]\d*(?:\.\d+)?)$/;

const CHARACTERS: Readonly<Record<string, string>> = { lt: "<", gt: ">", quot: '"', amp: "&" };

/** The words of `svg`, as they are read. */
const wordsIn = (svg: string): string =>
  [...svg.matchAll(/<text\b[^>]*>(.*?)<\/text>/gs)]
    .map(([, inside = ""]) =>
      inside
        .replace(/<[^>]*>/g, " ")
        .replace(/&(lt|gt|quot|amp);/g, (_, name: string) => CHARACTERS[name] ?? "")
        .replace(/\s+/g, " ")
        .trim(),
    )
    .filter((words) => words !== "")
    .join(", ")
    .slice(0, MOST_WORDS);

/** Draws `text` in the colours `look`, for a place `room` wide if one is given. */
const drawnIn = (id: string, text: string, look: Look, room?: number) =>
  render(id, text, {
    ...(room === undefined ? {} : { availableWidth: room }),
    config: {
      theme: "base",
      securityLevel: "stricter",
      maxTextSize: MOST_TEXT,
      maxEdges: MOST_EDGES,
      output: { cssVariables: false },
      themeVariables: look,
    },
  });

/** Dashes as numbers alone, or whole lines where one of them is too short to be seen. */
function dashesOf(written: string): string {
  const dashes = written.split(/[\s,]+/).map((dash) => dash.replace(/px$/, ""));
  if (dashes.join() === "none" || dashes.every((dash) => PLAIN_DASH.test(dash))) {
    return written.replaceAll("px", "");
  }
  return "none";
}

/** `svg` with nothing in it that moves, and its dashes plain: a picture of either isn't shown. */
const stilled = (svg: string): string =>
  svg
    .replace(/<animate\b[^>]*\/>/g, "")
    .replace(/stroke-dasharray="([^"]*)"/g, (_, dashes: string) => {
      return `stroke-dasharray="${dashesOf(dashes)}"`;
    });

/**
 * Draws `text` for a place `room` wide: as it is written, unless that is far too wide. Then it is
 * fitted there, and turned from top to bottom where that isn't enough and makes it narrower.
 */
async function arranged(id: string, text: string, look: Look, room: number | null) {
  const asWritten = await drawnIn(id, text, look);
  const isTooWide = ({ width }: { width: number }) =>
    room !== null && width * LEAST_OF_ITS_SIZE > room;
  if (room === null || !isTooWide(asWritten)) return { drawn: asWritten, written: asWritten.width };
  const fitted = await drawnIn(id, text, look, room);
  const turned =
    isTooWide(fitted) && room > TURNS_AT ? await drawnIn(id, text, look, TURNS_AT) : fitted;
  return turned.width < fitted.width
    ? { drawn: turned, written: asWritten.width, within: TURNS_AT }
    : { drawn: fitted, written: asWritten.width, within: room };
}

/** Draws a chart twice, once in each scheme. */
export async function draw({ id, text, light, dark, room }: Ask): Promise<Answer> {
  try {
    const { drawn, written, within } = await arranged(`light${id}`, text, light, room);
    const other = await drawnIn(`dark${id}`, text, dark, within);
    if (Math.max(drawn.svg.length, other.svg.length) > MOST_PICTURE) return { is: "too-large", id };
    return {
      is: "drawn",
      id,
      light: stilled(drawn.svg),
      dark: stilled(other.svg),
      width: Math.ceil(drawn.width),
      height: Math.ceil(drawn.height),
      written: Math.ceil(written),
      kind: drawn.diagramType,
      words: wordsIn(drawn.svg),
    };
  } catch (error) {
    if (!(error instanceof Error)) return { is: "mistake", id, message: String(error), line: null };
    if (Reflect.get(error, "code") === "LIMIT") return { is: "too-large", id };
    const said: unknown = Reflect.get(error, "shortMessage");
    const line: unknown = Reflect.get(error, "line");
    return {
      is: "mistake",
      id,
      message: (typeof said === "string" ? said : error.message).slice(0, MOST_WORDS),
      line: typeof line === "number" && line >= 1 ? line : null,
    };
  }
}

/** Answers each chart that `app` asks for. */
export function serve(app: {
  hear: (heard: (ask: Ask) => void) => void;
  say: (said: Answer | typeof READY) => void;
}): void {
  app.hear((ask) => void draw(ask).then(app.say));
  app.say(READY);
}
