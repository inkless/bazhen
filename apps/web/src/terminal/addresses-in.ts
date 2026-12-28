/** What an address may be made of. Any other character ends it, as a space or a quote does. */
const ADDRESS = /https?:\/\/[\w\-.~:/?#[\]@!$&'()*+,;=%\p{L}\p{M}\p{N}]+/giu;
/** What ends a sentence or an emphasis after an address, and not the address. */
const AFTER = /[.,:;!?'*([]$/;
const CLOSES: Readonly<Record<string, string>> = { ")": "(", "]": "[" };

/** `text`, which starts with an address, up to where that ends. */
function addressIn(text: string): string {
  const open: string[] = [];
  let end = 0;
  for (; end < text.length; end++) {
    const char = text.charAt(end);
    const opener = CLOSES[char];
    if (char === "(" || char === "[") open.push(char);
    // One that closes what was opened before the address, as in Markdown's `[words](address)`.
    else if (opener !== undefined && open.pop() !== opener) break;
  }
  const another = text.slice(0, end).search(/[,;'](?=https?:\/\/)/i);
  let address = text.slice(0, another < 0 ? end : another);
  while (AFTER.test(address)) address = address.slice(0, -1);
  return address;
}

/**
 * The http(s) addresses `text` has in it, each with where it starts. What a sentence puts around
 * one, as a full stop or brackets, isn't of it.
 */
export function addressesIn(text: string): { readonly address: string; readonly at: number }[] {
  const found: { address: string; at: number }[] = [];
  ADDRESS.lastIndex = 0;
  for (let match = ADDRESS.exec(text); match !== null; match = ADDRESS.exec(text)) {
    const address = addressIn(match[0]);
    ADDRESS.lastIndex = match.index + address.length;
    found.push({ address, at: match.index });
  }
  return found;
}
