import { render } from "mermaid";
import {
  type Answer,
  type Ask,
  type Look,
  MOST_EDGES,
  MOST_PICTURE,
  MOST_TEXT,
  MOST_WORDS,
  READY,
} from "./drawing-says.ts";

/** A chart that would be shown under this much of its size is arranged anew, to fit its place. */
const LEAST_OF_ITS_SIZE = 0.6;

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

/** Draws a chart twice, once in each scheme. */
export async function draw({ id, text, light, dark, room }: Ask): Promise<Answer> {
  try {
    const first = await drawnIn(`light${id}`, text, light);
    const isTooWide = room !== null && first.width * LEAST_OF_ITS_SIZE > room;
    const within = isTooWide ? room : undefined;
    const drawn = isTooWide ? await drawnIn(`light${id}`, text, light, within) : first;
    const other = await drawnIn(`dark${id}`, text, dark, within);
    if (Math.max(drawn.svg.length, other.svg.length) > MOST_PICTURE) return { is: "too-large", id };
    return {
      is: "drawn",
      id,
      light: drawn.svg,
      dark: other.svg,
      width: Math.ceil(drawn.width),
      height: Math.ceil(drawn.height),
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
