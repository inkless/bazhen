import { Button } from "@bazhen/web-ui/Button.tsx";
import { createContext, type RefObject, use } from "react";

/** What a compact window's screen opens its Details with. */
export interface DetailsDoor {
  readonly open: () => void;
  /** The button, which focus goes back to when Details closes. */
  readonly button: RefObject<HTMLButtonElement | null>;
}

/** Given only where the screen itself has to draw the way to its Details. */
export const DetailsContext = createContext<DetailsDoor | null>(null);

/** Opens Details from a terminal's own line in a compact window; nothing at any other size. */
export function DetailsButton() {
  const door = use(DetailsContext);
  return (
    door !== null && (
      <Button size="sm" ref={door.button} onPress={door.open}>
        Details
      </Button>
    )
  );
}
