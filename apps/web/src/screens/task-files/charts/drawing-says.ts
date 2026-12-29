/** The colours a chart is drawn in, by mermaid's names for them. */
export type Look = Readonly<Record<string, string | boolean>>;

/** What the worker is asked: a chart's text, and all else it may know. */
export interface Ask {
  readonly id: number;
  readonly text: string;
  readonly light: Look;
  readonly dark: Look;
  /** How wide its place is; null has it drawn as it is written. */
  readonly room: number | null;
}

/** What it answers: values alone, none within another, so that the frame can tell how much it is. */
export type Answer =
  | {
      readonly is: "drawn";
      readonly id: number;
      readonly light: string;
      readonly dark: string;
      readonly width: number;
      readonly height: number;
      /** How wide it is as it is written, before it is arranged for its place. */
      readonly written: number;
      /** Mermaid's name for what it is, such as `flowchart-v2`. */
      readonly kind: string;
      /** The words in it, one after another. */
      readonly words: string;
    }
  | {
      readonly is: "mistake";
      readonly id: number;
      readonly message: string;
      /** Counted from 1; null where mermaid names none. */
      readonly line: number | null;
    }
  | { readonly is: "too-large"; readonly id: number };

/** The most characters a chart is written in, and the most lines it may draw between its parts. */
export const MOST_TEXT = 50_000;
export const MOST_EDGES = 5_000;
/**
 * The longest picture of a chart in one scheme, in characters: a flowchart of about 370 lines. A
 * browser draws a picture on the app's own thread, which one this long holds up for less than 0.1 s on
 * a computer.
 */
export const MOST_PICTURE = 300_000;
/** The most characters of what is said of a chart: its words, or its mistake. */
export const MOST_WORDS = 300;

/** A chart that would be shown under this much of its size is arranged anew, to fit its place. */
export const LEAST_OF_ITS_SIZE = 0.6;

/** What a worker says once it can be asked. */
export const READY = "ready";
