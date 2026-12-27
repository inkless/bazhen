import { IconButton } from "@bazhen/web-ui/Button.tsx";
import { Tooltip } from "@bazhen/web-ui/Tooltip.tsx";
import { HidePanel, type HidePanelProps } from "./PanelButton.tsx";

export type PanelCornerProps = HidePanelProps & {
  /** Moves it to its other place; absent where it has one place. */
  move?: { to: "right" | "bottom"; onMove: () => void } | undefined;
  /** Gives it its larger size, or its own back; absent where it has one size. */
  size?: { isFull: boolean; onToggle: () => void } | undefined;
};

/** The end of every panel's head: what moves it, sizes it and hides it, in that order. */
export function PanelCorner({ move, size, ...hide }: PanelCornerProps) {
  const sizeTo = size?.isFull === true ? "Back to its size" : "Full size";
  return (
    <span className="panel-corner">
      {move !== undefined && (
        <Tooltip text={`Move to the ${move.to}`}>
          <IconButton
            size="sm"
            icon={`panel-${move.to}`}
            aria-label={`Move to the ${move.to}`}
            onPress={move.onMove}
          />
        </Tooltip>
      )}
      {size !== undefined && (
        <Tooltip text={sizeTo}>
          <IconButton
            size="sm"
            icon={size.isFull ? "minimize-2" : "maximize-2"}
            aria-label={sizeTo}
            onPress={size.onToggle}
          />
        </Tooltip>
      )}
      <HidePanel {...hide} />
    </span>
  );
}
