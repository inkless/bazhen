import { ToggleButton } from "@bazhen/web-ui/ToggleButton.tsx";
import "./dock.css";

export type ShellsButtonProps = {
  /** How many shells the agent has, listed or not. */
  count: number;
  shown: boolean;
  onToggle: () => void;
};

/** Shows and hides an agent's shells, from its head. */
export const ShellsButton = ({ count, shown, onToggle }: ShellsButtonProps) => (
  <span className="shells-button">
    <ToggleButton isSelected={shown} onChange={onToggle}>{`Shells ${count}`}</ToggleButton>
  </span>
);
