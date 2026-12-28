/** A width and a height, in px. */
export interface Size {
  readonly width: number;
  readonly height: number;
}

/** A place in a picture, as shares of its width and height, and where in the stage it is to stand. */
export interface Anchor {
  readonly share: { readonly x: number; readonly y: number };
  readonly at: { readonly x: number; readonly y: number };
}

/** How many times its own size a picture may be pinched to. */
const MOST = 4;

/** The scale at which `picture` fits `stage` whole; never over its own size. */
export const fitOf = (picture: Size, stage: Size): number =>
  Math.min(1, stage.width / picture.width, stage.height / picture.height);

/** `scale` within what a pinch may reach, or null, which fits it to the window, at the least. */
export const pinched = (scale: number, fit: number): number | null =>
  scale <= fit * 1.02 ? null : Math.min(scale, MOST);

/** How far the stage is scrolled for `anchor` to stand where it should in a picture of `drawn` size. */
export const scrollFor = ({ share, at }: Anchor, drawn: Size) => ({
  left: Math.max(0, share.x * drawn.width - at.x),
  top: Math.max(0, share.y * drawn.height - at.y),
});
