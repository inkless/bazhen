import type { DesktopAnswer } from "./desktop-bridge.ts";
import { type Kept, NAME_MAX, greetedAs, namedAs } from "./computers.ts";
import { type Greeting, shownLine } from "./remote/lines.ts";
import { isDestination } from "./remote/ssh.ts";

/** What is asked of the world as a computer is added or changed. */
export interface Asked {
  /** Who answers at `destination`, or why no one does. */
  readonly greets: (
    destination: string,
  ) => Promise<{ readonly greeting: Greeting } | { readonly why: string }>;
  /** What the computer whose Bazhen is `daemonId` is called here; undefined for one that isn't here. */
  readonly nameOf: (daemonId: string) => string | undefined;
}

/** The computer as it is to be kept, or what to answer where nothing is. */
export type Decided = { readonly kind: "keep"; readonly kept: Kept } | DesktopAnswer;

const NO_SUCH_NAME = "ssh takes no such name. Try it in a terminal first.";
const refused = (why: string): DesktopAnswer => ({ kind: "refused", why });
const keepsOld = (why: string) =>
  refused(`Nothing was changed, and the old address is kept. ${why}`);

/**
 * What adding the computer at `destination` comes to. `name` is what the person calls it where it
 * has no name of its own, null before they were asked; `appId` is what this app is to be there.
 */
export async function added(
  { destination, name, appId }: Pick<Kept, "destination" | "appId"> & { name: string | null },
  { greets, nameOf }: Asked,
): Promise<Decided> {
  if (!isDestination(destination)) return refused(NO_SUCH_NAME);
  const found = await greets(destination);
  if (!("greeting" in found)) return refused(found.why);
  const { daemonId, port, name: own } = found.greeting;
  const known = nameOf(daemonId);
  if (known !== undefined) return refused(`That is ${known}, which is here already.`);
  const called = shownLine(own ?? name ?? "", NAME_MAX);
  if (called === "") {
    const host = destination.replace(/^ssh:\/\//, "").replace(/^.*@/, "");
    return { kind: "unnamed", name: shownLine(host, NAME_MAX) };
  }
  const kept = { destination, daemonId, port, appId, name: called, door: null, isRenamed: false };
  return { kind: "keep", kept };
}

/**
 * What changing a computer to what was `typed` comes to. `now` gives it as it is kept at the time,
 * undefined once it was removed. No one is called where only the name is new.
 */
export async function changed(
  now: () => Kept | undefined,
  typed: Pick<Kept, "name" | "destination">,
  { greets, nameOf }: Asked,
): Promise<Decided> {
  const before = now();
  if (before === undefined) return { kind: "given_up" };
  const { destination } = typed;
  if (destination === before.destination) {
    return { kind: "keep", kept: namedAs(before, typed.name) };
  }
  if (!isDestination(destination)) return keepsOld(NO_SUCH_NAME);
  const found = await greets(destination);
  const old = now();
  if (old === undefined) return { kind: "given_up" };
  if (!("greeting" in found)) {
    // ssh's own words may end without a full stop.
    const why = found.why.replace(/[^.!?]$/, "$&.");
    return keepsOld(`${why} Try again once that computer is on, or remove it and add it again.`);
  }
  const { greeting } = found;
  if (greeting.daemonId !== old.daemonId) {
    const known = nameOf(greeting.daemonId) ?? shownLine(greeting.name ?? "", NAME_MAX);
    return keepsOld(`${known || "Another Bazhen"} answers there, not ${old.name}.`);
  }
  return { kind: "keep", kept: greetedAs({ ...namedAs(old, typed.name), destination }, greeting) };
}
