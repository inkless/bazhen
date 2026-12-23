import type { TuiTheme } from "@bazhen/protocol/web";

/** The part of a start that names its terminal set, left out where the device chose none. */
export const inTheme = (theme: TuiTheme | null) => (theme === null ? {} : { theme });
