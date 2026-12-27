import type { Ref } from "react";
import { PanelButton } from "../../shell/PanelButton.tsx";

export type ShellsButtonProps = {
  /** How many shells the agent has, listed or not. */
  count: number;
  shown: boolean;
  onToggle: () => void;
  ref?: Ref<HTMLButtonElement>;
};

/** Shows and hides an agent's shells, from its line. */
export const ShellsButton = ({ count, shown, onToggle, ref }: ShellsButtonProps) => (
  <PanelButton
    panel="Shells"
    icon="square-terminal"
    label={`Shells ${count}`}
    action="dock.toggle"
    isOpen={shown}
    onToggle={onToggle}
    ref={ref}
  />
);
