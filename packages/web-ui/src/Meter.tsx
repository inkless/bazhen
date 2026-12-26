import { Meter as AriaMeter } from "react-aria-components";
import type { Tone } from "./tone.ts";

export type MeterProps = {
  /** A percentage, 0 to 100. */
  value: number;
  /** The caller's, from thresholds its screen sets: the meter doesn't judge its own value. */
  tone: Tone;
  /** What is measured, such as "Context used": the meter's accessible name. */
  label: string;
  /** What its figure says, where the percentage alone isn't all there is to say. */
  figure?: string | undefined;
};

/** How full something is, such as an agent's context: a short bar and its figure as text. */
export function Meter({ value, tone, label, figure }: MeterProps) {
  return (
    <AriaMeter
      value={value}
      valueLabel={figure}
      aria-label={label}
      className="meter"
      data-tone={tone}
    >
      {({ percentage, valueText }) => (
        <>
          <span className="meter-track">
            <span className="meter-fill" style={{ width: `${percentage}%` }} />
          </span>
          <span className="meter-figure">{valueText}</span>
        </>
      )}
    </AriaMeter>
  );
}
