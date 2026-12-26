import { type ReactNode, useId } from "react";
import { SwitchButton, SwitchField, Text } from "react-aria-components";

export interface SwitchProps {
  readonly label: ReactNode;
  /** One line that says more of it, read out after its label and its state. */
  readonly help?: ReactNode;
  readonly isSelected: boolean;
  readonly isDisabled?: boolean;
  readonly onChange: (isSelected: boolean) => void;
}

/** One thing that is on or off, and stays so. The whole line, its words too, is what a press is on. */
export function Switch({ label, help, isSelected, isDisabled = false, onChange }: SwitchProps) {
  const named = useId();
  return (
    <SwitchField
      aria-labelledby={named}
      isSelected={isSelected}
      isDisabled={isDisabled}
      onChange={onChange}
    >
      <SwitchButton className="switch">
        {(now) => (
          <>
            <span className="switch-words">
              <span id={named} className="switch-label">
                {label}
              </span>
              {help !== undefined && (
                <Text slot="description" className="switch-help">
                  {help}
                </Text>
              )}
            </span>
            <span className="switch-track" data-selected={now.isSelected || undefined}>
              <span className="switch-thumb" />
            </span>
          </>
        )}
      </SwitchButton>
    </SwitchField>
  );
}
