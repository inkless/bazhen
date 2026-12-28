import { useEffect, useRef, useState } from "react";
import { type Opened, canMove, canvasSize, openPicture, useLessMotion } from "./pictures.ts";

/** Why a picture that was read isn't shown. */
export const UNSHOWN = {
  damaged: "This picture is damaged, so it can't be shown.",
  "too-many": "It is too large to show here: 50 million pixels is the most for a picture.",
} as const;

/** The picture `blob` is, once the browser has read it, or why it can't be shown; null until then. */
export function useOpened(blob: Blob): Opened | keyof typeof UNSHOWN | null {
  const [seen, setSeen] = useState<Opened | keyof typeof UNSHOWN | null>(null);
  useEffect(() => openPicture(blob, setSeen), [blob]);
  return seen;
}

/**
 * The picture `blob` is, of the file `name`, never wider than its room, and its size in pixels.
 * For a person who asked for less motion an animated one stands still at its first frame.
 */
export function Picture({ blob, name }: { blob: Blob; name: string }) {
  const seen = useOpened(blob);
  if (seen === null) return null;
  if (typeof seen === "string") return <p className="reader-said">{UNSHOWN[seen]}</p>;
  const { naturalWidth, naturalHeight } = seen.image;
  return (
    <figure>
      <Drawn opened={seen} type={blob.type} name={name} />
      <figcaption>{`${naturalWidth} × ${naturalHeight} pixels`}</figcaption>
    </figure>
  );
}

type DrawnProps = { opened: Opened; type: string; name: string };

/** A picture that is read, of `type`; its room is its own from the start. */
export function Drawn({ opened: { url, image }, type, name }: DrawnProps) {
  const isStill = useLessMotion() && canMove(type);
  if (isStill) return <Still image={image} name={name} />;
  return <img src={url} alt={name} width={image.naturalWidth} height={image.naturalHeight} />;
}

/**
 * `image` at its first frame, which it stands at while it isn't on the page itself. One with more
 * pixels than a canvas may have is drawn smaller.
 */
function Still({ image, name }: { image: HTMLImageElement; name: string }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const { width, height } = canvasSize(image);
  useEffect(
    () => ref.current?.getContext("2d")?.drawImage(image, 0, 0, width, height),
    [image, width, height],
  );
  return <canvas ref={ref} width={width} height={height} role="img" aria-label={name} />;
}
