// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "./needs-you/needs.fixture.ts";
import { useKeyOf } from "./request-key.ts";

const { mount, unmount } = mounted();
afterEach(unmount);

/** The hook, whose new keys count up from 1. */
function keys() {
  const seen: ReturnType<typeof useKeyOf>[] = [];
  let count = 0;
  const Probe = () => {
    seen.push(useKeyOf(() => `key-${++count}`));
    return null;
  };
  mount(() => undefined, null).render(createElement(Probe));
  return seen.slice(0, 1);
}

describe("useKeyOf", () => {
  it("keeps a request's key until it is settled, and gives another request its own", () => {
    const found = keys().map(({ keyOf, settle }) => {
      const [first, again, other] = [{ a: 1 }, { a: 1 }, { a: 2 }].map(keyOf);
      settle();
      return [first, again, other, keyOf({ a: 2 })];
    });
    expect(found).toEqual([["key-1", "key-1", "key-2", "key-3"]]);
  });
});
