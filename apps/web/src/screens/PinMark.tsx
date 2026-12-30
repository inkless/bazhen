import { IconButton } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { Tooltip } from "@bazhen/web-ui/Tooltip.tsx";
import "./pin-mark.css";

export type PinMarkProps = {
  /** That of its picture, which describes what is pinned. */
  id: string;
  /** What is pinned, as its line names it. */
  called: string;
  /** Opens what is pinned, as its line does. */
  onOpen: () => void;
  /** Unpins it, by a mouse; without it the pin is a picture. */
  onUnpin?: (() => void) | undefined;
};

/**
 * The pin on the line of what is pinned. It is a button for a mouse alone: a finger that just misses the
 * line would unpin what it meant to open.
 */
export const PinMark = ({ id, called, onOpen, onUnpin }: PinMarkProps) => (
  <>
    <span className="pin-mark" id={id}>
      <Icon name="pin" size="sm" label="Pinned" />
    </span>
    {onUnpin !== undefined && (
      <span className="pin-mark-unpin">
        <Tooltip text={`Unpin ${called}`}>
          <IconButton
            size="sm"
            icon="pin"
            aria-label={`Unpin ${called}`}
            excludeFromTabOrder
            preventFocusOnPress
            onPress={({ pointerType }) => (pointerType === "touch" ? onOpen() : onUnpin())}
          />
        </Tooltip>
      </span>
    )}
  </>
);
