import type { PastedImage } from "./image-paste.ts";
import { useSlow } from "./use-slow.ts";
import { imageWords } from "./words.ts";

/** An image on its way into the terminal, once that is slow, or why it wasn't pasted. */
export const ImageNotice = ({ image }: { readonly image: PastedImage }) => {
  const isSlow = useSlow(image === "uploading");
  if (image === "uploading" && !isSlow) return null;
  return (
    <p role="status" className="terminal-words">
      {imageWords(image)}
    </p>
  );
};
