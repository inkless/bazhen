import { Button } from "@bazhen/web-ui/Button.tsx";
import { createContext, type RefObject, use } from "react";
import { PanelButton } from "./PanelButton.tsx";

/** What a screen opens its Details with. */
export interface DetailsDoor {
  /** Whether they are open beside or over the screen; absent where they take its place. */
  readonly isOpen?: boolean;
  /** Opens them, or closes them where they are open. */
  readonly press: () => void;
  readonly button: RefObject<HTMLButtonElement | null>;
}

/** Given to a screen that has Details, to draw the way to them on its terminal's line. */
export const DetailsContext = createContext<DetailsDoor | null>(null);

/** Shows and hides Details from a terminal's line; nothing on a screen without any. */
export function DetailsButton() {
  const door = use(DetailsContext);
  if (door === null) return null;
  const { isOpen, press, button } = door;
  if (isOpen === undefined) {
    return (
      <Button size="sm" ref={button} onPress={press}>
        Details
      </Button>
    );
  }
  return (
    <PanelButton
      panel="Details"
      label="Details"
      icon="info"
      action="details.toggle"
      isOpen={isOpen}
      onToggle={press}
      ref={button}
    />
  );
}
