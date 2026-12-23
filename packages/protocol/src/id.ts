/**
 * Files, by name and content, as one SHA-256 in hex: each `name\0content\0`, in name order. Of the
 * files in `packages/protocol/schema/`, it is the protocol id, as the Rust crates hash it too.
 */
export async function filesHash(files: Readonly<Record<string, string>>): Promise<string> {
  const text = Object.keys(files)
    .toSorted()
    .map((name) => `${name}\0${files[name]}\0`)
    .join("");
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, "0")).join("");
}
