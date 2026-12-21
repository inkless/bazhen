import { type ReactNode, createElement } from "react";
import { StoresContext } from "../store/hooks.ts";
import { fakeStores } from "../store/stores.fixture.ts";

/**
 * The subjects over a client with no daemon, for the tests of the screens above them, which may
 * not reach the store: `Provide` hands them down, and the rest is `fakeStores`' (what the client
 * was asked, and the frames a test makes). An action answers what `answer` makes of its path.
 */
export function fakeSubjects(answer?: (path: string) => unknown) {
  const fake = fakeStores(answer);
  const Provide = ({ children }: { children?: ReactNode }) =>
    createElement(StoresContext, { value: fake.stores }, children);
  return { ...fake, Provide };
}
