// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { useConnection } from "./connection.ts";
import { usePairing } from "./pairing.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

type Pair = ReturnType<typeof usePairing>;

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** Pairs through the hook as drawn, saying each `link` drawn to `links`. */
function Pairs({ links, take }: { links: string[]; take: (pair: Pair) => void }) {
  take(usePairing());
  links.push(useConnection().link);
  return null;
}

it("leaves the connection unpaired until the code is taken, then connecting", async () => {
  const fake = fakeSubjects(() => ({ deviceId: wireId("dev", 1), name: "Phone" }));
  const links: string[] = [];
  const pairs: Pair[] = [];
  const take = (pair: Pair) => pairs.push(pair);
  const root = createRoot(document.createElement("div"));
  act(() => root.render(createElement(fake.Provide, null, createElement(Pairs, { links, take }))));
  act(() => fake.unpair());
  await act(() => Promise.all(pairs.slice(-1).map((pair) => pair("ABCD-EFGH", ""))));
  act(() => root.unmount());
  expect(links).toEqual(["up", "unpaired", "connecting"]);
});
