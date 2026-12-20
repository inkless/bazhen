import { LAMP_TONES, type LampState } from "./tone.ts";

export type LampProps = {
  state: LampState;
  /** The state in words beside the shape. Without one, the line holding the lamp must say it. */
  label?: string;
};

/**
 * A state at a glance. The shape is decoration, hidden from assistive technology, so the state is
 * always in text too: the label, or a visually hidden one in the line that holds the lamp.
 */
export function Lamp({ state, label }: LampProps) {
  const tone = LAMP_TONES[state];
  const shape = <span className="lamp" data-state={state} data-tone={tone} aria-hidden="true" />;
  if (label === undefined) return shape;
  return (
    <span className="lamp-label" data-tone={tone}>
      {shape}
      {label}
    </span>
  );
}
