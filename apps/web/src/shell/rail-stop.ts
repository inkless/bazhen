/** Marks the control in the rail's lists that the fleet's key puts focus on: a list's tab stop. */
export const RAIL_STOP = { "data-rail-stop": "" };

/** The control marked with `RAIL_STOP` in `region`, if a list drew one there. */
export const railStopIn = (region: Element) =>
  region.querySelector<HTMLElement>("[data-rail-stop]");
