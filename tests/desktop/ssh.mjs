// Stands in for ssh in the desktop suite, first on the app's PATH: it says what `bazhen remote app`
// would on the computer named, joins the app's socket to that computer's stand-in, and ends as its
// input is closed. What each computer is stands in a file of its name beside this one.
import { appendFileSync, readFileSync, watchFile } from "node:fs";
import { connect, createServer } from "node:net";
import { join } from "node:path";
import { createInterface } from "node:readline";

const words = process.argv.slice(2);
const destination = words.at(-2) ?? "";
const forward = words[words.indexOf("-L") + 1] ?? "";
const socket = words.includes("-L") ? forward.slice(0, forward.indexOf(":127.0.0.1:")) : null;
const file = join(import.meta.dirname, `${destination}.json`);

const ends = (says, code) => {
  process.stderr.write(`${says}\n`, () => process.exit(code));
};
const says = (line) => process.stdout.write(`bazhen-remote ${JSON.stringify(line)}\n`);
const read = () => {
  try {
    return JSON.parse(readFileSync(file, "utf8"));
  } catch {
    return null;
  }
};

const computer = read();
await new Promise((resolve) => setTimeout(resolve, computer?.takes ?? 0));
if (computer === null || computer.isGone) {
  ends(`ssh: Could not resolve hostname ${destination}: Name or service not known`, 255);
} else {
  const { v = 1, daemonId, name, port, pass, refused } = computer;
  process.stdout.write("Welcome\n");
  if (refused) says({ v, refused });
  else says({ v, greeting: { daemonId, port, version: "0.1.0", ...(name && { name }) } });
  const input = createInterface({ input: process.stdin });
  input.on("line", (line) => {
    appendFileSync(join(import.meta.dirname, "said"), `${line}\n`);
    // In the version the app settled on.
    if (!refused) says({ v: JSON.parse(line).v, pass: { pass, expiresInMs: 600_000 } });
  });
  input.on("close", () => process.exit(0));
  if (socket !== null) {
    createServer((comes) => {
      const leads = connect(port, "127.0.0.1");
      for (const [one, other] of [
        [comes, leads],
        [leads, comes],
      ]) {
        one.on("error", () => one.destroy());
        one.on("close", () => other.destroy());
        one.pipe(other);
      }
    }).listen(socket);
  }
  watchFile(file, { interval: 50 }, () => {
    if (read()?.isGone) ends(`Connection to ${destination} closed by remote host.`, 255);
  });
}
