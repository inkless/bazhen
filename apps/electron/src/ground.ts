import { readFileSync, writeFileSync } from "node:fs";
import { LOOK } from "./look.ts";

type Scheme = keyof typeof LOOK;

/** The window's ground, under the page and before there is one. */
export interface Ground {
  /** What to open the window on, on a system that is `scheme`: the page's last there. */
  opening(scheme: Scheme): string;
  /**
   * The ground for the `colour` the page says it has, kept for the next start on a system that is
   * `scheme`; Bazhen's own for a page that says none, as a notice doesn't.
   */
  said(colour: string | null, scheme: Scheme): string;
}

const HEX = /^#[0-9a-f]{6}$/i;

function kept(file: string): Partial<Record<Scheme, unknown>> {
  try {
    const read: unknown = JSON.parse(readFileSync(file, "utf8"));
    return typeof read === "object" && read !== null ? read : {};
  } catch {
    // None is kept yet, or what is there is no use.
    return {};
  }
}

/** The ground as `file` keeps it from one start to the next. */
export function groundIn(file: string): Ground {
  const last = kept(file);
  return {
    opening(scheme) {
      const colour = last[scheme];
      return typeof colour === "string" && HEX.test(colour) ? colour : LOOK[scheme].bg;
    },
    said(colour, scheme) {
      if (colour === null || !HEX.test(colour)) return LOOK[scheme].bg;
      if (last[scheme] !== colour) {
        last[scheme] = colour;
        try {
          writeFileSync(file, JSON.stringify(last));
        } catch (error) {
          console.error(`bazhen: the window's colour isn't kept: ${String(error)}`);
        }
      }
      return colour;
    },
  };
}
