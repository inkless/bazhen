import { TERMINAL_IMAGE_MAX_BYTES } from "@bazhen/protocol/web";

/** An image pasted in a terminal, through the view it was pasted in. */
interface Upload {
  readonly terminalId: string;
  readonly view: string;
  readonly image: Blob;
  readonly signal: AbortSignal;
}

/** Has the daemon keep an image, and answers the path of its file there, or why there is none. */
export type UploadImage = (upload: Upload) => Promise<{ readonly path: string } | Refused>;

export type Refused =
  | { readonly why: "too large" | "not a picture" | "can't type" }
  | { readonly why: "failed"; readonly message: string };

/** An image on its way into a terminal, or why it isn't in it. */
export type PastedImage = "uploading" | Refused;

/** `path` as a program reads a file dropped on its terminal: one word, whatever is in it. */
export const asDropped = (path: string): string =>
  path.replace(/[\s!"#$&'()*;<>?[\\\]^`{|}~]/g, "\\$&");

type Keep = (image: Blob, signal: AbortSignal) => ReturnType<UploadImage>;

interface Page {
  /** Whether Ctrl+V pastes here, and isn't only a key of the program's. */
  readonly pastesByCtrlV: () => boolean;
  /** What keeps an image pasted now; null where nothing does. */
  readonly upload: () => Keep | null;
  /** The person pasted an image: takes the terminal, and keeps it until the returned release. */
  readonly began: () => () => void;
  /** Pastes a file's path, unless this view lost the terminal, and answers whether it did. */
  readonly paste: (path: string) => boolean;
  /** Sends the program Ctrl+V. */
  readonly sendKey: () => void;
  readonly tell: (now: PastedImage | null) => void;
}

interface Pastes {
  /** Whether `event` is a Ctrl+V left to the browser, which pastes for it. */
  readonly takesKey: (event: KeyboardEvent) => boolean;
  /** Gives up what is being pasted. */
  readonly release: () => void;
}

/** The V key in any layout, as the browser and xterm.js tell it. */
const V = 86;

/**
 * Pastes an image in `host` as the path of a file the daemon keeps it in, which an agent attaches.
 * The clipboard is read only as the person pastes, so the browser asks nothing.
 */
export function takePastes(host: HTMLElement, page: Page): Pastes {
  const ended = new AbortController();
  const { signal } = ended;
  /** Whether the next paste is Ctrl+V's. */
  let byKey = false;
  /** Images pasted that aren't in the terminal yet, each after the one before it. */
  let going = 0;
  let last = Promise.resolve();
  let refused: Refused | null = null;
  let told: PastedImage | null = null;
  const tell = () => {
    const now = going > 0 ? "uploading" : refused;
    if (now === told || signal.aborted) return;
    told = now;
    page.tell(now);
  };

  const put = async (image: Blob, keep: Keep): Promise<Refused | null> => {
    if (image.size > TERMINAL_IMAGE_MAX_BYTES) return { why: "too large" };
    const kept = await keep(image, signal);
    if ("why" in kept) return kept;
    return page.paste(asDropped(kept.path)) ? null : { why: "can't type" };
  };
  const take = (image: Blob, keep: Keep) => {
    const release = page.began();
    going += 1;
    last = last.then(async () => {
      const why = signal.aborted ? null : await put(image, keep);
      refused = why ?? refused;
      going -= 1;
      tell();
      release();
    });
  };

  const pasted = (event: ClipboardEvent) => {
    const key = byKey;
    byKey = false;
    const data = event.clipboardData;
    const keep = page.upload();
    const text = data?.getData("text/plain") ?? "";
    const images = Array.from(data?.files ?? []).filter(({ type }) => type.startsWith("image/"));
    const isImage = keep !== null && images.length > 0 && (key || text === "");
    if (!isImage && !(key && text === "")) return;
    event.preventDefault();
    event.stopPropagation();
    if (!isImage) return page.sendKey();
    if (going === 0) refused = null;
    for (const image of images) take(image, keep);
    tell();
  };
  const pressed = () => {
    if (going > 0) return;
    refused = null;
    tell();
  };
  const on = { capture: true, signal };
  host.addEventListener("paste", pasted, on);
  host.addEventListener("keydown", pressed, on);
  host.addEventListener("pointerdown", pressed, on);
  return {
    takesKey(event) {
      if (event.type !== "keydown") return false;
      const { ctrlKey, shiftKey, altKey, metaKey } = event;
      const isCtrlV = event.keyCode === V && ctrlKey && !shiftKey && !altKey && !metaKey;
      byKey = isCtrlV && page.pastesByCtrlV();
      // Held down, it would paste the image again and again.
      if (byKey && event.repeat) {
        byKey = false;
        event.preventDefault();
        return true;
      }
      return byKey;
    },
    release: () => ended.abort(),
  };
}
