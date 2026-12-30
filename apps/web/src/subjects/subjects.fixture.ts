import type { PresetDefinition } from "@bazhen/protocol/web";
import { type ReactNode, createElement } from "react";
import { StoresContext } from "../store/hooks.ts";
import { type Serve, fakeStores } from "../store/stores.fixture.ts";

export type { Serve, Served } from "../store/stores.fixture.ts";

/** An id of `kind` in the form the protocol takes, the `n`th of its kind. */
export const wireId = (kind: string, n: number) =>
  `${kind}_${"0".repeat(12)}7${"0".repeat(3)}8${String(n).padStart(15, "0")}`;

/**
 * The subjects over a client with no daemon, for the tests of the screens above them, which may
 * not reach the store: `Provide` hands them down, and the rest is `fakeStores`' (what the client
 * was asked, and the frames a test makes). An action answers what `answer` makes of its path, and
 * a view opened what `serve` makes of it. `startsUp` false: the socket hasn't opened yet.
 * `presets` are those read already; null for none read yet.
 */
export function fakeSubjects(
  answer?: (path: string) => unknown,
  serve?: Serve,
  startsUp = true,
  presets?: readonly PresetDefinition[] | null,
) {
  const fake = fakeStores(answer, serve, startsUp, presets);
  const Provide = ({ children }: { children?: ReactNode }) =>
    createElement(StoresContext, { value: fake.stores }, children);
  return { ...fake, Provide };
}

/** What the client throws when the daemon refuses with `code`. */
export const refused = (code: string, message: string) =>
  Object.assign(new Error(message), { problem: { code, message, retryable: false } });
