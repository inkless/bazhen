import type { KeyboardEvent, ReactNode, Ref } from "react";
import { Label, TextArea as AriaTextArea, TextField } from "react-aria-components";

export interface TextAreaProps {
  /** What its words are for, drawn above it: "Your answer to api". */
  label: ReactNode;
  value: string;
  onChange: (value: string) => void;
  /** How many lines it shows before it scrolls; a person can drag it taller. */
  rows?: number;
  maxLength?: number | undefined;
  /** Its words can be read and copied, not changed, as while they are being sent. */
  isReadOnly?: boolean;
  /** What a page's keys call it, as a place focus can go to. */
  "data-stop"?: string;
  onKeyDown?: ((event: KeyboardEvent<HTMLTextAreaElement>) => void) | undefined;
  ref?: Ref<HTMLTextAreaElement>;
}

/** A field for lines of text, as wide as what holds it. Enter starts a line; it sends nothing. */
export function TextArea({
  label,
  value,
  onChange,
  rows = 3,
  maxLength,
  isReadOnly = false,
  "data-stop": stop,
  onKeyDown,
  ref,
}: TextAreaProps) {
  return (
    <TextField
      className="text-area"
      value={value}
      onChange={onChange}
      isReadOnly={isReadOnly}
      {...(maxLength !== undefined && { maxLength })}
    >
      <Label className="text-area-label">{label}</Label>
      <AriaTextArea
        ref={ref}
        className="text-area-input"
        rows={rows}
        data-stop={stop}
        {...(onKeyDown && { onKeyDown })}
      />
    </TextField>
  );
}
