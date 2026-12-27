import { createContext, type ReactNode, type RefObject, use } from "react";
import { PanelButton } from "./PanelButton.tsx";

/** What a screen opens its Details with. */
export interface DetailsDoor {
  /** Whether they are open beside or over the screen. */
  readonly isOpen: boolean;
  /** Opens them, or closes them where they are open. */
  readonly press: () => void;
  readonly button: RefObject<HTMLButtonElement | null>;
}

/** Given to a screen that has Details, to draw the way to them on its terminal's line. */
export const DetailsContext = createContext<DetailsDoor | null>(null);

/** Details as a tab of the screen's own. */
export interface DetailsTab {
  readonly isPicked: boolean;
  readonly onPick: () => void;
  readonly panel: ReactNode;
}

/** Given to a screen that has tabs of its own in a compact window, to draw its Details as the last. */
export const DetailsTabContext = createContext<DetailsTab | null>(null);

/** Shows and hides Details from a terminal's line; nothing on a screen without any. */
export function DetailsButton() {
  const door = use(DetailsContext);
  if (door === null) return null;
  const { isOpen, press, button } = door;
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
