import { Button } from "@bazhen/web-ui/Button.tsx";
import { Tooltip, type TooltipProps } from "@bazhen/web-ui/Tooltip.tsx";
import { useKeyHint } from "../../shell/PanelButton.tsx";
import { type Place, newShellIn } from "./places.ts";

type NewShellButtonProps = {
  /** Where the shell opens, which the button's name and its tooltip say. */
  place: Place;
  opening: boolean;
  onPress: () => void;
  size?: "md" | "sm";
  /** Which side the tooltip is on, where the usual one covers what the person reads. */
  tooltipSide?: TooltipProps["placement"];
};

/** Opens a standalone shell in `place` at once, with the key that does so in its tooltip. */
export function NewShellButton({
  place,
  opening,
  onPress,
  size = "md",
  tooltipSide = "top",
}: NewShellButtonProps) {
  const { text, described, spoken } = useKeyHint(newShellIn(place), "shell.standalone");
  return (
    <>
      <Tooltip text={text} placement={tooltipSide}>
        <Button
          {...described}
          size={size}
          aria-label={newShellIn(place)}
          isPending={opening}
          onPress={onPress}
        >
          New shell
        </Button>
      </Tooltip>
      {spoken}
    </>
  );
}
