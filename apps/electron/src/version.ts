/**
 * The version of what the app needs of a Bazhen, on this computer and over ssh: when it grows, and
 * what never changes, stands in `crates/bazhen-protocol/src/remote.rs`, whose number this is too.
 */
export const VERSION = 1;
/** That of a Bazhen here whose health answer has none: it is of before health said it. */
export const UNSAID = 1;

export const isVersion = (v: unknown): v is number => Number.isSafeInteger(v) && Number(v) > 0;

/**
 * The version that an app of `app` and a Bazhen of `bazhen` both speak, as each speaks its own and
 * the one before, or which of them is too old for the other.
 */
export function spoken(app: number, bazhen: number): number | "app" | "bazhen" {
  if (Math.abs(app - bazhen) <= 1) return Math.min(app, bazhen);
  return app < bazhen ? "app" : "bazhen";
}
