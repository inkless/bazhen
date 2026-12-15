import {
  Button as AriaButton,
  Input,
  Label,
  SearchField as AriaSearchField,
} from "react-aria-components";
import { Icon } from "./Icon.tsx";

export interface SearchFieldProps {
  /** What it searches, as its label reads: "Filter shortcuts". Required, as a field needs a name. */
  label: string;
  /** The label is read out but not drawn, where a heading beside the field already says it. */
  hideLabel?: true;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  autoFocus?: true;
}

/**
 * A field that narrows a list as it is typed in. Escape clears it, and a second Escape is left to
 * what holds it, such as a sheet that closes; the clear button shows while it holds text.
 */
export function SearchField({
  label,
  hideLabel,
  value,
  onChange,
  placeholder,
  autoFocus,
}: SearchFieldProps) {
  return (
    <AriaSearchField
      className="search-field"
      value={value}
      onChange={onChange}
      {...(autoFocus && { autoFocus })}
    >
      <Label className={hideLabel ? "visually-hidden" : "search-label"}>{label}</Label>
      <div className="search-box">
        <Icon name="search" size="sm" />
        <Input className="search-input" {...(placeholder !== undefined && { placeholder })} />
        <AriaButton className="search-clear" aria-label="Clear">
          <Icon name="x" size="sm" />
        </AriaButton>
      </div>
    </AriaSearchField>
  );
}
