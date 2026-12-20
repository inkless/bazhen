/**
 * What a status means, which decides its colours: each tone is `color.tone.<tone>.*` in
 * design/tokens/. A screen or a configuration picks a tone, never a colour.
 */
export const TONES = ["neutral", "accent", "positive", "caution", "attention", "danger"] as const;

export type Tone = (typeof TONES)[number];

/** An agent's or a shell's live state, each drawn as a shape of its own. */
export const LAMP_STATES = [
  "needs-you",
  "working",
  "finished",
  "idle",
  "failing",
  "starting",
  "not-answering",
  "failed-to-start",
  "closing",
  "lost",
] as const;

export type LampState = (typeof LAMP_STATES)[number];

/** The tone each lamp state is drawn in. */
export const LAMP_TONES: Readonly<Record<LampState, Tone>> = {
  "needs-you": "attention",
  working: "positive",
  finished: "accent",
  idle: "neutral",
  failing: "caution",
  starting: "neutral",
  "not-answering": "caution",
  "failed-to-start": "danger",
  closing: "neutral",
  lost: "caution",
};
