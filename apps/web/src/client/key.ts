/**
 * This browser's own key, which it proves itself to a paired daemon with: made here, kept by the
 * browser for this address, and never readable, by this page either.
 */

/** A key, as the pass is asked for with it. */
export interface Key {
  /** Which key it is: the public half's, so no secret. */
  readonly name: string;
  /** The `DPoP` header (RFC 9449) of a POST to `url`, for the daemon's `nonce`. */
  proof(url: string, nonce: string): Promise<string>;
}

/** Where this browser keeps its keys: one for each daemon that this address has led to. */
export interface Keys {
  /** Whether any is kept; rejects where that can't be read. */
  any(): Promise<boolean>;
  /** The key for the daemon `id`; null where there is none. */
  of(id: string): Promise<Key | null>;
  /** A new key, kept only once `keep` is called; rejects where this browser can't keep one. */
  create(): Promise<{ readonly key: Key; keep(id: string): Promise<void> }>;
  /** Forgets `key`, the daemon `id`'s: not one that another tab has kept in its place since. */
  forget(id: string, key: Key): Promise<void>;
}

/** Said where the browser makes no key, as it does only for an address it holds to be safe. */
export const NOT_SAFE =
  "This browser can't pair at this address. Open Bazhen at an https address, or at 127.0.0.1 through a tunnel.";
/** Said where the browser keeps nothing, as some do in a private window. */
export const KEEPS_NOTHING =
  "This browser keeps nothing for this address, so it can't pair. If this is a private window, use an ordinary one.";

const ALGORITHM = { name: "ECDSA", namedCurve: "P-256" } as const;
const DATABASE = "bazhen";
const STORE = "keys";

/** What is kept for a daemon. */
interface Kept {
  readonly privateKey: CryptoKey;
  readonly jwk: JsonWebKey;
}

const base64url = (bytes: Uint8Array) =>
  btoa(String.fromCharCode(...bytes))
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replaceAll("=", "");

const part = (json: object) => base64url(new TextEncoder().encode(JSON.stringify(json)));

const nameOf = ({ jwk }: Kept) => jwk.x ?? "";

const keyOf = ({ privateKey, jwk }: Kept): Key => ({
  name: nameOf({ privateKey, jwk }),
  async proof(url, nonce) {
    const header = { typ: "dpop+jwt", alg: "ES256", jwk };
    const iat = Math.floor(Date.now() / 1000);
    const claims = { jti: crypto.randomUUID(), htm: "POST", htu: url, iat, nonce };
    const signed = `${part(header)}.${part(claims)}`;
    const signature = await crypto.subtle.sign(
      { name: ALGORITHM.name, hash: "SHA-256" },
      privateKey,
      new TextEncoder().encode(signed),
    );
    return `${signed}.${base64url(new Uint8Array(signature))}`;
  },
});

/** What `request` gives. */
const answer = <T>(request: IDBRequest<T>) =>
  new Promise<T>((resolve, reject) => {
    request.addEventListener("success", () => resolve(request.result));
    request.addEventListener("error", () => reject(request.error ?? new Error("no storage")));
  });

/** What `ask` gives of the keys kept here, once it is done for good. */
const run = async <T>(
  mode: IDBTransactionMode,
  ask: (store: IDBObjectStore) => IDBRequest<T>,
): Promise<T> => {
  const opening = indexedDB.open(DATABASE, 1);
  opening.addEventListener("upgradeneeded", () => opening.result.createObjectStore(STORE));
  const database = await answer(opening);
  try {
    const change = database.transaction(STORE, mode);
    const done = new Promise<void>((resolve, reject) => {
      change.addEventListener("complete", () => resolve());
      change.addEventListener("abort", () => reject(change.error ?? new Error("no storage")));
    });
    const [given] = await Promise.all([answer(ask(change.objectStore(STORE))), done]);
    return given;
  } finally {
    database.close();
  }
};

/** The keys of this browser, for this page's address. */
export function browserKeys(): Keys {
  return {
    any: async () => (await run("readonly", (store) => store.count())) > 0,
    async of(id) {
      const kept = await run<Kept | undefined>("readonly", (store) => store.get(id));
      return kept === undefined ? null : keyOf(kept);
    },
    async create() {
      if (!window.isSecureContext) throw new Error(NOT_SAFE);
      const { privateKey, publicKey } = await crypto.subtle.generateKey(ALGORITHM, false, ["sign"]);
      const { x = "", y = "" } = await crypto.subtle.exportKey("jwk", publicKey);
      const jwk = { kty: "EC", crv: ALGORITHM.namedCurve, x, y };
      const made: Kept = { privateKey, jwk };
      try {
        // Kept for a moment, as a browser may read here and keep nothing: known before a code is used.
        await run("readwrite", (store) => {
          store.put(made, "tried");
          return store.delete("tried");
        });
      } catch {
        throw new Error(KEEPS_NOTHING);
      }
      return {
        key: keyOf(made),
        async keep(id) {
          await run("readwrite", (store) => store.put(made, id));
          // Firefox asks the person, and answers only once they do.
          void navigator.storage?.persist?.();
        },
      };
    },
    forget: async (id, key) => {
      await run<Kept | undefined>("readwrite", (store) => {
        const kept = store.get(id);
        kept.addEventListener("success", () => {
          if (kept.result !== undefined && nameOf(kept.result) === key.name) store.delete(id);
        });
        return kept;
      });
    },
  };
}
