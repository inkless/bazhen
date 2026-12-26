import { TerminalImage } from "@bazhen/protocol/web";
import type { Client } from "../client/client.ts";
import { ProblemError, UNREACHABLE } from "../client/http.ts";

/** An image pasted in a terminal, through the view it was pasted in. */
interface Pasted {
  readonly terminalId: string;
  readonly view: string;
  readonly image: Blob;
  readonly signal: AbortSignal;
}

/** The path of the file the daemon keeps an image in, or why it keeps none. */
type Kept =
  | { readonly path: string }
  | { readonly why: "not a picture" | "can't type" }
  | { readonly why: "failed"; readonly message: string };

/** Has the daemon keep an image a person pasted, in a file its programs can read. */
export const uploadImageWith =
  (client: Pick<Client, "upload">) =>
  async ({ terminalId, view, image, signal }: Pasted): Promise<Kept> => {
    const path = `/v1/terminals/${terminalId}/images?view=${encodeURIComponent(view)}`;
    try {
      return await client.upload(path, image, TerminalImage, signal);
    } catch (err) {
      const { code, message } = err instanceof ProblemError ? err.problem : UNREACHABLE;
      if (code === "conflict") return { why: "can't type" };
      if (code === "unsupported") return { why: "not a picture" };
      return { why: "failed", message };
    }
  };
