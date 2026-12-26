import type { ReactNode } from "react";
import { CheckboxButton, CheckboxField } from "react-aria-components";
import { Icon } from "./Icon.tsx";

export interface CheckboxProps {
  /** What it picks, which is its name. */
  readonly children: ReactNode;
  readonly isSelected: boolean;
  readonly isDisabled?: boolean;
  readonly onChange: (isSelected: boolean) => void;
}

/** One of a list that a button after it acts on. What is on or off by itself is a `Switch`. */
export function Checkbox({ children, isSelected, isDisabled = false, onChange }: CheckboxProps) {
  return (
    <CheckboxField isSelected={isSelected} isDisabled={isDisabled} onChange={onChange}>
      <CheckboxButton className="checkbox">
        {(now) => (
          <>
            <span className="checkbox-box" data-selected={now.isSelected || undefined}>
              {now.isSelected && <Icon name="check" size="sm" />}
            </span>
            <span className="checkbox-label">{children}</span>
          </>
        )}
      </CheckboxButton>
    </CheckboxField>
  );
}
