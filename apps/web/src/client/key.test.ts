import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { KEEPS_NOTHING, NOT_SAFE, browserKeys } from "./key.ts";

const URL = "http://127.0.0.1:7900/v1/pass";
const ONE = "host_one";

/** Something a page listens to, as a request or a transaction of IndexedDB's is. */
class Told extends EventTarget {
  result: unknown = undefined;
  error: Error | null = null;
}

/**
 * The browser's storage, as far as the keys use it: one store, whose requests are answered in turn
 * and whose transaction completes after the last. While `full`, it keeps nothing it is given.
 */
function storage() {
  const kept = new Map<string, unknown>();
  const is = { full: false };
  const open = () => {
    const opening = new Told();
    opening.result = { transaction, createObjectStore: () => undefined, close: () => undefined };
    queueMicrotask(() => opening.dispatchEvent(new Event("success")));
    return opening;
  };
  const transaction = (_store: string, mode: string) => {
    const change = new Told();
    const before = new Map(kept);
    let left = 0;
    const answered = (ask: () => unknown) => {
      const request = new Told();
      left += 1;
      setTimeout(() => {
        request.result = ask();
        request.dispatchEvent(new Event("success"));
        left -= 1;
        if (left > 0) return;
        if (is.full && mode === "readwrite") {
          kept.clear();
          for (const [id, key] of before) kept.set(id, key);
          change.error = new Error("no room");
        }
        change.dispatchEvent(new Event(change.error === null ? "complete" : "abort"));
      }, 0);
      return request;
    };
    const store = {
      count: () => answered(() => kept.size),
      get: (id: string) => answered(() => kept.get(id)),
      put: (key: unknown, id: string) => answered(() => void kept.set(id, key)),
      delete: (id: string) => answered(() => void kept.delete(id)),
    };
    return Object.assign(change, { objectStore: () => store });
  };
  return { kept, is, factory: { open } };
}

let browser = storage();

beforeEach(() => {
  browser = storage();
  vi.stubGlobal("indexedDB", browser.factory);
  vi.stubGlobal("window", { isSecureContext: true });
});
afterEach(() => vi.unstubAllGlobals());

const bytes = (text: string) =>
  Uint8Array.from(atob(text.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
const said = (part: string): unknown => JSON.parse(new TextDecoder().decode(bytes(part)));
const text: unknown = expect.any(String);
const time: unknown = expect.any(Number);

describe("this browser's keys", () => {
  it("sign a proof for one request and one nonce, with nothing of the private half in it", async () => {
    const { key } = await browserKeys().create();
    const [header = "", claims = "", signature = ""] = (await key.proof(URL, "n1")).split(".");
    const jwk = { kty: "EC", crv: "P-256", x: key.name, y: text };
    expect(said(header)).toEqual({ typ: "dpop+jwt", alg: "ES256", jwk });
    expect(said(claims)).toEqual({
      jti: text,
      htm: "POST",
      htu: URL,
      iat: time,
      nonce: "n1",
    });
    const [, y = ""] = new TextDecoder().decode(bytes(header)).split('"y":"');
    const shown = { kty: "EC", crv: "P-256", x: key.name, y: y.slice(0, 43) };
    const algorithm = { name: "ECDSA", namedCurve: "P-256" };
    const by = await crypto.subtle.importKey("jwk", shown, algorithm, false, ["verify"]);
    const signed = new TextEncoder().encode(`${header}.${claims}`);
    const how = { name: "ECDSA", hash: "SHA-256" };
    expect(await crypto.subtle.verify(how, by, bytes(signature), signed)).toBe(true);
  });

  it("are kept once they are to be, each under its daemon, and can't be read out", async () => {
    const keys = browserKeys();
    const made = await keys.create();
    expect([await keys.any(), await keys.of(ONE)]).toEqual([false, null]);
    await made.keep(ONE);
    expect([await keys.any(), (await keys.of(ONE))?.name, await keys.of("host_two")]).toEqual([
      true,
      made.key.name,
      null,
    ]);
    expect(browser.kept.get(ONE)).toMatchObject({ privateKey: { extractable: false } });
  });

  it("are forgotten one by one: not one that took another's place meanwhile", async () => {
    const keys = browserKeys();
    const [old, other] = [await keys.create(), await keys.create()];
    await old.keep(ONE);
    await other.keep(ONE);
    await keys.forget(ONE, old.key);
    expect((await keys.of(ONE))?.name).toBe(other.key.name);
    await keys.forget(ONE, other.key);
    expect(await keys.of(ONE)).toBeNull();
  });

  it("aren't made where the browser keeps nothing, or the address isn't safe, and it says which", async () => {
    browser.is.full = true;
    await expect(browserKeys().create()).rejects.toThrow(KEEPS_NOTHING);
    vi.stubGlobal("window", { isSecureContext: false });
    await expect(browserKeys().create()).rejects.toThrow(NOT_SAFE);
    expect(browser.kept.size).toBe(0);
  });
});
