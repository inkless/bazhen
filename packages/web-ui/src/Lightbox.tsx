import {
  createContext,
  type ReactNode,
  type RefObject,
  use,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Dialog as AriaDialog, Modal, ModalOverlay } from "react-aria-components";
import { IconButton } from "./Button.tsx";
import { type Anchor, type Size, fitOf, pinched, scrollFor } from "./lightbox-zoom.ts";

export interface LightboxProps {
  /** What the picture is called, in its head. */
  name: string;
  /** A `LightboxStage`: what it shows may change while the lightbox stays. */
  children: ReactNode;
  /** Asked once, by its button, Escape or a press beside the picture. */
  onClose: () => void;
}

/** What the lightbox around it is of, and what closes it. */
const Around = createContext({ name: "", close: () => {} });

/** A picture over the page, modal. */
export function Lightbox({ name, children, onClose }: LightboxProps) {
  const hasAsked = useRef(false);
  const close = () => {
    if (hasAsked.current) return;
    hasAsked.current = true;
    onClose();
  };
  return (
    <ModalOverlay
      isOpen
      isDismissable
      onOpenChange={close}
      className="modal-overlay lightbox-overlay"
    >
      <Modal className="lightbox">
        <AriaDialog aria-label={name} className="lightbox-dialog">
          <div className="lightbox-head">
            <span className="lightbox-name">{name}</span>
            <IconButton icon="x" aria-label="Close" onPress={close} />
          </div>
          <Around value={{ name, close }}>{children}</Around>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}

export interface LightboxStageProps {
  /** The picture's own size; null while there is none, only words in its place. */
  size: Size | null;
  /** The picture, which is drawn as large as what it is in, or the words. */
  children: ReactNode;
}

/** What a lightbox shows. */
export function LightboxStage({ size, children }: LightboxStageProps) {
  const { close } = use(Around);
  if (size !== null) return <Zoomed size={size}>{children}</Zoomed>;
  return (
    <div className="lightbox-stage" onClick={(e) => e.target === e.currentTarget && close()}>
      <div className="lightbox-words">{children}</div>
    </div>
  );
}

/**
 * A picture as large as the window lets it be whole. A click or a tap shows it at its own
 * size with the place pressed kept under it, and another whole again; two fingers show it at any size
 * between and over.
 */
function Zoomed({ size, children }: { size: Size; children: ReactNode }) {
  const { name, close } = use(Around);
  const stage = useRef<HTMLDivElement>(null);
  const room = useRoom(stage);
  /** Null while it fits the window. */
  const [scale, setScale] = useState<number | null>(null);
  const anchor = useRef<Anchor | null>(null);
  const fit = room === null ? 1 : fitOf(size, room);
  const drawnScale = scale ?? fit;
  const width = size.width * drawnScale;
  const height = size.height * drawnScale;
  useLayoutEffect(() => {
    if (anchor.current === null) return;
    stage.current?.scrollTo(scrollFor(anchor.current, { width, height }));
    anchor.current = null;
  }, [width, height]);
  usePinch(stage, fit, drawnScale, (next, to) => {
    anchor.current = to;
    setScale(next);
  });
  const isLarger = scale !== null;
  const canGrow = isLarger || fit < 1;
  return (
    <div
      ref={stage}
      className="lightbox-stage"
      // Its own size is scrolled by the keys that scroll a page.
      tabIndex={isLarger ? 0 : undefined}
      onClick={(e) => e.target === e.currentTarget && close()}
    >
      <button
        type="button"
        className="lightbox-picture"
        aria-label={
          canGrow ? `${name}, ${isLarger ? "fit it to the window" : "show it at full size"}` : name
        }
        data-larger={isLarger || undefined}
        disabled={!canGrow}
        style={{ width, height }}
        onClick={(e) => {
          anchor.current = anchorAt(stage.current, e.currentTarget, e.detail === 0 ? null : e);
          setScale(isLarger ? null : 1);
        }}
      >
        {children}
      </button>
    </div>
  );
}

/** The size of what the picture has to fit in, as it changes too; null until it is drawn. */
function useRoom(stage: RefObject<HTMLElement | null>): Size | null {
  const [room, setRoom] = useState<Size | null>(null);
  useLayoutEffect(() => {
    const element = stage.current;
    if (element === null) return undefined;
    // The whole of it, as a scroll bar comes and goes with the picture's size.
    const measure = () => setRoom({ width: element.offsetWidth, height: element.offsetHeight });
    measure();
    const seen = new ResizeObserver(measure);
    seen.observe(element);
    return () => seen.disconnect();
  }, [stage]);
  return room;
}

type Place = { readonly clientX: number; readonly clientY: number };

/** The place of `picture` that is at `place` now, kept where it is; its middle for none. */
function anchorAt(stage: Element | null, picture: Element, place: Place | null): Anchor | null {
  if (stage === null) return null;
  const [around, box] = [stage.getBoundingClientRect(), picture.getBoundingClientRect()];
  if (box.width === 0 || box.height === 0) return null;
  if (place === null) {
    const middle = { x: around.width / 2, y: around.height / 2 };
    return { share: { x: 0.5, y: 0.5 }, at: middle };
  }
  return {
    share: { x: (place.clientX - box.x) / box.width, y: (place.clientY - box.y) / box.height },
    at: { x: place.clientX - around.x, y: place.clientY - around.y },
  };
}

/** Where two fingers are between, and how far apart. */
function between([a, b]: readonly Touch[]) {
  if (a === undefined || b === undefined) return null;
  return {
    clientX: (a.clientX + b.clientX) / 2,
    clientY: (a.clientY + b.clientY) / 2,
    apart: Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY),
  };
}

/** Tells `onPinch` each scale two fingers on the stage ask for, and the place they hold. */
function usePinch(
  stage: RefObject<HTMLElement | null>,
  fit: number,
  scale: number,
  onPinch: (scale: number | null, anchor: Anchor | null) => void,
) {
  const latest = useRef({ fit, scale, onPinch });
  useLayoutEffect(() => {
    latest.current = { fit, scale, onPinch };
  });
  useEffect(() => {
    const element = stage.current;
    if (element === null) return undefined;
    let began: { apart: number; scale: number } | null = null;
    const onStart = ({ touches }: TouchEvent) => {
      const two = touches.length === 2 ? between([...touches]) : null;
      began = two && { apart: two.apart, scale: latest.current.scale };
    };
    const onMove = (event: TouchEvent) => {
      const two = between([...event.touches]);
      if (began === null || two === null || began.apart === 0) return;
      // Or the browser would zoom the whole page.
      event.preventDefault();
      const picture = element.querySelector(".lightbox-picture");
      const next = pinched((began.scale * two.apart) / began.apart, latest.current.fit);
      latest.current.onPinch(next, picture && anchorAt(element, picture, two));
    };
    element.addEventListener("touchstart", onStart, { passive: true });
    element.addEventListener("touchend", onStart, { passive: true });
    element.addEventListener("touchmove", onMove, { passive: false });
    return () => {
      element.removeEventListener("touchstart", onStart);
      element.removeEventListener("touchend", onStart);
      element.removeEventListener("touchmove", onMove);
    };
  }, [stage]);
}
