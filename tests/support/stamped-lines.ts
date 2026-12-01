/**
 * Whole lines out of a stream that arrives in chunks cut anywhere, each written after the time
 * its end arrived. The daemon stamps none of its own, and a soak matches its lines to a sample's
 * time.
 */
export class StampedLines {
  readonly #write: (text: string) => void;
  readonly #now: () => string;
  #cut = "";

  constructor(write: (text: string) => void, now = () => new Date().toISOString()) {
    this.#write = write;
    this.#now = now;
  }

  append(chunk: string): void {
    const text = this.#cut + chunk;
    const last = text.lastIndexOf("\n");
    if (last === -1) {
      this.#cut = text;
      return;
    }
    this.#cut = text.slice(last + 1);
    const stamp = this.#now();
    this.#write(
      text
        .slice(0, last)
        .split("\n")
        .map((line) => `${stamp} ${line}\n`)
        .join(""),
    );
  }

  /** Writes the line the stream ended inside of, if it did. */
  end(): void {
    if (this.#cut === "") return;
    this.#write(`${this.#now()} ${this.#cut}\n`);
    this.#cut = "";
  }
}
