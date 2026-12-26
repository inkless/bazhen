/** What a clipboard holds as it is pasted. */
interface Held {
  readonly images?: readonly File[];
  readonly text?: string;
}

export const picture = (name = "one.png", type = "image/png") =>
  new File(["picture"], name, { type });

/** The event a browser pastes with, which happy-dom makes none of. */
export const pasteOf = ({ images = [], text = "" }: Held): Event =>
  Object.assign(new Event("paste", { bubbles: true, cancelable: true }), {
    clipboardData: { files: images, getData: () => text },
  });

export const ctrlV = (init: KeyboardEventInit = {}) =>
  new KeyboardEvent("keydown", {
    key: "v",
    code: "KeyV",
    keyCode: 86,
    ctrlKey: true,
    bubbles: true,
    cancelable: true,
    ...init,
  });
