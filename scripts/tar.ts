// A tar of a few files, the same bytes for the same files on every computer. The two programs named
// `tar`, GNU's and a Mac's, each take other options for that.

export interface TarFile {
  readonly name: string;
  readonly mode: number;
  readonly data: Uint8Array;
}

const BLOCK = 512;

/** `text` in a field of `length` bytes, which must keep one for the zero that ends it. */
function field(text: string, length: number): Buffer {
  if (text.length >= length) throw new Error(`${text} is too long for a tar's header`);
  const out = Buffer.alloc(length);
  out.write(text, "latin1");
  return out;
}

const octal = (value: number, length: number) =>
  field(value.toString(8).padStart(length - 1, "0"), length);

/** The header of the ustar format, of a plain file that belongs to root by number and by no name. */
function header({ name, mode, data }: TarFile, seconds: number): Buffer {
  if (!/^[\x20-\x7e]+$/.test(name)) throw new Error(`${name} isn't plain ASCII`);
  const parts = [
    field(name, 100),
    octal(mode, 8),
    octal(0, 8),
    octal(0, 8),
    octal(data.length, 12),
    octal(seconds, 12),
    // The checksum, which counts itself as spaces.
    Buffer.from(" ".repeat(8)),
    Buffer.from("0"),
    Buffer.alloc(100),
    Buffer.from("ustar\u000000"),
  ];
  const out = Buffer.concat(parts, BLOCK);
  const sum = out.reduce((total, byte) => total + byte, 0);
  octal(sum, 7).copy(out, 148);
  return out;
}

/** `files` in their order, each as if last changed at `seconds` since 1970. */
export function tarred(files: readonly TarFile[], seconds: number): Buffer {
  const blocks = files.flatMap((file) => [
    header(file, seconds),
    file.data,
    Buffer.alloc((BLOCK - (file.data.length % BLOCK)) % BLOCK),
  ]);
  return Buffer.concat([...blocks, Buffer.alloc(2 * BLOCK)]);
}
