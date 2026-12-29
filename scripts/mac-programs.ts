// What a Mac's program says of itself, read from its bytes (Mach-O, 64 bit, for one processor).

const MAGIC = 0xfeedfacf;
const HEADER = 32;
const SEGMENT = 0x19;
const SIGNATURE = 0x1d;
const BUILT_FOR = 0x32;

export const isMacProgram = (data: Buffer): boolean =>
  data.length >= HEADER && data.readUInt32LE(0) === MAGIC;

/** Each of the program's load commands: which it is, and where it begins. */
function* commandsOf(program: Buffer): Generator<[command: number, at: number]> {
  let at = HEADER;
  for (let left = program.readUInt32LE(16); left > 0; left -= 1) {
    yield [program.readUInt32LE(at), at];
    at += program.readUInt32LE(at + 4);
  }
}

/** The first macOS that `program` runs on, as `[13, 0]`; none where it doesn't say. */
export function systemOf(program: Buffer): readonly [major: number, minor: number] | undefined {
  for (const [command, at] of commandsOf(program)) {
    if (command !== BUILT_FOR) continue;
    const system = program.readUInt32LE(at + 12);
    return [system >>> 16, (system >>> 8) & 0xff];
  }
  return undefined;
}

/**
 * `program` without its signature, which is its end, and without what its head says of how long that is:
 * the same before and after somebody signs it anew.
 */
export function unsigned(program: Buffer): Buffer {
  const bare = Buffer.from(program);
  let end = bare.length;
  for (const [command, at] of commandsOf(program)) {
    if (command === SIGNATURE) {
      end = program.readUInt32LE(at + 8);
      bare.fill(0, at + 12, at + 16);
    }
    // The last segment holds the signature: how long it is, in memory and in the file.
    if (command === SEGMENT && program.toString("latin1", at + 8, at + 18) === "__LINKEDIT") {
      bare.fill(0, at + 32, at + 40);
      bare.fill(0, at + 48, at + 56);
    }
  }
  return bare.subarray(0, end);
}
