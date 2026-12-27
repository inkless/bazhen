import { randomUUID, webcrypto } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { BrowserContext } from "@playwright/test";
import { socketCall } from "./daemons.ts";

/** A browser's key as a file holds it, which a browser's own can't be written to. */
export interface PairedKey {
  /** The page's address that it was paired at. */
  readonly origin: string;
  readonly daemonId: string;
  readonly privateJwk: webcrypto.JsonWebKey;
}

/** Where the global setup keeps the key it paired with the daemon at `home`: in that home, which teardown removes. */
const keyFile = (home: string) => join(home, "browser.json");

/** The key of the run's browsers, which the global setup paired with the daemon at `home`. */
export async function keyAt(home: string): Promise<PairedKey> {
  const kept: PairedKey = JSON.parse(await readFile(keyFile(home), "utf8"));
  return kept;
}

export const keepKey = (home: string, key: PairedKey) =>
  writeFile(keyFile(home), JSON.stringify(key), { mode: 0o600 });

/**
 * A fresh pairing code, asked of the daemon at `home` over its socket, as `bazhen devices pair`
 * does.
 */
export async function issueCode(home: string): Promise<string> {
  const body = await socketCall(home, "POST", "/v1/pairing/codes");
  const code: unknown = Reflect.get(Object(body), "code");
  if (typeof code !== "string") throw new Error(`no code in ${JSON.stringify(body)}`);
  return code;
}

const ECDSA = { name: "ECDSA", namedCurve: "P-256" } as const;
const base64url = (part: string | ArrayBuffer) =>
  (typeof part === "string" ? Buffer.from(part) : Buffer.from(new Uint8Array(part))).toString(
    "base64url",
  );

const publicOf = ({ kty, crv, x, y }: webcrypto.JsonWebKey) => ({ kty, crv, x, y });

/** Posts to `path` at `origin` with a proof of `privateJwk`, and answers the body and the daemon's id. */
async function proving(
  origin: string,
  path: string,
  privateJwk: webcrypto.JsonWebKey,
  body?: object,
): Promise<{ daemonId: string; said: unknown }> {
  const challenge = await fetch(`${origin}/v1/pass/challenge`, { method: "POST" });
  const daemonId = String(Reflect.get(Object(await challenge.json()), "daemonId"));
  const signing = await webcrypto.subtle.importKey("jwk", privateJwk, ECDSA, false, ["sign"]);
  const header = { typ: "dpop+jwt", alg: "ES256", jwk: publicOf(privateJwk) };
  const claims = {
    jti: randomUUID(),
    htm: "POST",
    htu: `${origin}${path}`,
    iat: Math.floor(Date.now() / 1000),
    nonce: challenge.headers.get("dpop-nonce"),
  };
  const signed = [header, claims].map((part) => base64url(JSON.stringify(part))).join(".");
  const signature = await webcrypto.subtle.sign(
    { name: ECDSA.name, hash: "SHA-256" },
    signing,
    Buffer.from(signed),
  );
  const res = await fetch(`${origin}${path}`, {
    method: "POST",
    headers: {
      origin,
      dpop: `${signed}.${base64url(signature)}`,
      ...(body !== undefined && { "content-type": "application/json" }),
    },
    ...(body !== undefined && { body: JSON.stringify(body) }),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${path} at ${origin}: ${res.status} ${text}`);
  return { daemonId, said: JSON.parse(text) };
}

/** Pairs a key made here with the daemon at `home`, whose page is at `origin`, under `name`. */
export async function pairKey(home: string, origin: string, name: string): Promise<PairedKey> {
  const { privateKey } = await webcrypto.subtle.generateKey(ECDSA, true, ["sign", "verify"]);
  const privateJwk = await webcrypto.subtle.exportKey("jwk", privateKey);
  const body = { code: await issueCode(home), name };
  const { daemonId } = await proving(origin, "/v1/pairing", privateJwk, body);
  return { origin, daemonId, privateJwk };
}

/** A pass that `key` gets, as the headers a page's request shows it in. */
export async function passOf(key: PairedKey): Promise<{ origin: string; authorization: string }> {
  const { said } = await proving(key.origin, "/v1/pass", key.privateJwk);
  return {
    origin: key.origin,
    authorization: `Bearer ${String(Reflect.get(Object(said), "pass"))}`,
  };
}

/**
 * Puts `key` where the page keeps a browser's own (apps/web/src/client/key.ts), so that `context`'s
 * pages are a paired browser's. A page of the same address, with nothing on it, does it.
 */
export async function giveKey(context: BrowserContext, key: PairedKey): Promise<void> {
  const page = await context.newPage();
  const empty = `${key.origin}/a-page-to-put-a-key-from`;
  await page.route(empty, (route) => route.fulfill({ contentType: "text/html", body: "" }));
  await page.goto(empty);
  const { daemonId, privateJwk } = key;
  await page.evaluate(`(async () => {
    const privateKey = await crypto.subtle.importKey(
      "jwk", ${JSON.stringify(privateJwk)}, ${JSON.stringify(ECDSA)}, false, ["sign"],
    );
    await new Promise((resolve, reject) => {
      const opening = indexedDB.open("bazhen", 1);
      opening.onupgradeneeded = () => opening.result.createObjectStore("keys");
      opening.onerror = () => reject(opening.error);
      opening.onsuccess = () => {
        const change = opening.result.transaction("keys", "readwrite");
        const kept = { privateKey, jwk: ${JSON.stringify(publicOf(privateJwk))} };
        change.objectStore("keys").put(kept, ${JSON.stringify(daemonId)});
        change.onabort = () => reject(change.error);
        change.oncomplete = () => {
          opening.result.close();
          resolve();
        };
      };
    });
  })()`);
  await page.close();
}

/**
 * Dismisses the open notices of the daemon at `home` over its socket, as the specs count what the
 * inbox holds.
 */
export async function dismissNotices(home: string): Promise<void> {
  const state = await socketCall(home, "GET", "/v1/state");
  const notices: unknown = Reflect.get(Object(state), "notices");
  for (const notice of Array.isArray(notices) ? notices : []) {
    if (Reflect.get(Object(notice), "state") !== "open") continue;
    const id = String(Reflect.get(Object(notice), "id"));
    await socketCall(home, "POST", `/v1/notices/${id}/dismiss`, { idempotencyKey: `e2e-${id}` });
  }
}
