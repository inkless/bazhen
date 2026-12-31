import { keepFieldShown } from "@bazhen/web-ui/show-field.ts";
import { type RefObject, useEffect } from "react";
import { useSizeClass } from "../../shell/size.ts";

/**
 * On a phone, keeps a card's box in sight as its keyboard takes room from what scrolls the cards.
 * `around` finds what holds that, given `place`; it is the same function in every draw.
 */
export function useBoxShown(
  place: RefObject<HTMLElement | null>,
  around: (place: HTMLElement) => HTMLElement | null,
) {
  const isPhone = useSizeClass() === "compact";
  useEffect(() => {
    const holds = isPhone && place.current !== null ? around(place.current) : null;
    return holds === null ? undefined : keepFieldShown(holds);
  }, [isPhone, place, around]);
}
