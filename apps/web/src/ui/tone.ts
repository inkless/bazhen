/**
 * What a status means, which decides its colours: each tone is `color.tone.<tone>.*` in
 * design/tokens/. A screen or a configuration picks a tone, never a colour.
 */
export const TONES = ["neutral", "accent", "positive", "caution", "attention", "danger"] as const;

export type Tone = (typeof TONES)[number];
