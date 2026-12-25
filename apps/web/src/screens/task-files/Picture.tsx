import { useEffect, useRef, useState, useSyncExternalStore } from "react";

/**
 * The most pixels a picture may have, which lets a photo of 48 megapixels through: a file of a few
 * hundred kilobytes can be drawn as hundreds of millions.
 */
const MOST_PIXELS = 50_000_000;

/** The most pixels of a canvas on an iPhone before iOS 18: a larger one stays blank, with no error. */
const MOST_CANVAS_PIXELS = 4096 * 4096;

const onMotion = (changed: () => void) => {
  const query = matchMedia("(prefers-reduced-motion: reduce)");
  query.addEventListener("change", changed);
  return () => query.removeEventListener("change", changed);
};

/** A picture the browser has read, which it draws only once it is on the page. */
type Seen = { readonly url: string; readonly image: HTMLImageElement };

/**
 * The picture `blob` is, of the file `name`, never wider than its room, and its size in pixels.
 * For a person who asked for less motion an animated one stands still at its first frame.
 */
export function Picture({ blob, name }: { blob: Blob; name: string }) {
  const [seen, setSeen] = useState<Seen | "broken" | "too-many" | null>(null);
  const isStill = useSyncExternalStore(
    onMotion,
    () => matchMedia("(prefers-reduced-motion: reduce)").matches,
  );
  useEffect(() => {
    const gone = new AbortController();
    const url = URL.createObjectURL(blob);
    const image = new Image();
    const { signal } = gone;
    const onLoad = () => {
      const pixels = image.naturalWidth * image.naturalHeight;
      setSeen(pixels > MOST_PIXELS ? "too-many" : { url, image });
    };
    image.addEventListener("load", onLoad, { signal });
    image.addEventListener("error", () => setSeen("broken"), { signal });
    image.src = url;
    return () => {
      gone.abort();
      // One still loading would report its address gone, on the console.
      if (!image.complete) image.removeAttribute("src");
      URL.revokeObjectURL(url);
    };
  }, [blob]);
  if (seen === null) return null;
  if (seen === "broken")
    return <p className="reader-said">This picture is damaged, so it can't be shown.</p>;
  if (seen === "too-many") {
    return (
      <p className="reader-said">
        It is too large to show here: 50 million pixels is the most for a picture.
      </p>
    );
  }
  const { naturalWidth, naturalHeight } = seen.image;
  const canMove = blob.type !== "image/jpeg";
  return (
    <figure>
      {isStill && canMove ? (
        <Still image={seen.image} name={name} />
      ) : (
        <img src={seen.url} alt={name} />
      )}
      <figcaption>{`${naturalWidth} × ${naturalHeight} pixels`}</figcaption>
    </figure>
  );
}

/**
 * `image` at its first frame, which it stands at while it isn't on the page itself. One with more
 * pixels than a canvas may have is drawn smaller.
 */
function Still({ image, name }: { image: HTMLImageElement; name: string }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const { naturalWidth, naturalHeight } = image;
  const scale = Math.min(1, Math.sqrt(MOST_CANVAS_PIXELS / (naturalWidth * naturalHeight)));
  const width = Math.max(1, Math.floor(naturalWidth * scale));
  const height = Math.max(1, Math.floor(naturalHeight * scale));
  useEffect(
    () => ref.current?.getContext("2d")?.drawImage(image, 0, 0, width, height),
    [image, width, height],
  );
  return <canvas ref={ref} width={width} height={height} role="img" aria-label={name} />;
}
