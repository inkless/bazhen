import { type PointerEvent, useState } from "react";
import type { SpendingDay } from "../../subjects/spending.ts";
import { amountIn, amountOverBar, amountSaid, dayName, type Unit } from "./words.ts";

/** The most days that each have room for their amount over their bar, on a phone too. */
const MOST_SAID = 7;
/** Every so many days, counted back from today, one is named under its bar. */
const NAMED_EVERY = 7;

export interface DayBarsProps {
  /** The first to the last, which is today. */
  readonly days: readonly SpendingDay[];
  readonly unit: Unit;
}

/** What each day took, as a bar. Few have their amounts over them; of many, one is said at a time. */
export const DayBars = (props: DayBarsProps) =>
  props.days.length > MOST_SAID ? <ManyDays {...props} /> : <FewDays {...props} />;

/** How high each day's bar is, in percent of the highest. */
function heightsOf({ days, unit }: DayBarsProps): readonly number[] {
  const amounts = days.map(({ spent }) => amountIn(spent, unit));
  const most = Math.max(...amounts);
  return amounts.map((amount) => (most === 0 ? 0 : (amount / most) * 100));
}

const Bar = ({ height }: { height: number }) => (
  <span className="day-bar-room" aria-hidden="true">
    {height > 0 && (
      <span className="day-bar" data-tone="accent" style={{ blockSize: `${height}%` }} />
    )}
  </span>
);

function FewDays({ days, unit }: DayBarsProps) {
  const heights = heightsOf({ days, unit });
  return (
    <ol className="day-bars">
      {days.map(({ day, spent }, at) => (
        <li key={day}>
          <span className="day-bar-amount">{amountOverBar(spent, unit)}</span>
          <Bar height={heights[at] ?? 0} />
          <span className="day-bar-name">
            {at === days.length - 1 ? "Today" : dayName(day, "short")}
          </span>
        </li>
      ))}
    </ol>
  );
}

/**
 * The bars are too narrow for a finger each, so one range lies over them all: a press or the pointer
 * says the day it is at, and the arrows go from day to day.
 */
function ManyDays({ days, unit }: DayBarsProps) {
  const [picked, pick] = useState<string | null>(null);
  const heights = heightsOf({ days, unit });
  const last = days.length - 1;
  const highest = heights.lastIndexOf(100);
  const found = days.findIndex(({ day }) => day === picked);
  const at = found >= 0 ? found : highest >= 0 ? highest : last;
  const said = (n: number) => {
    const day = days[n];
    return day === undefined ? "" : amountSaid(day.spent, unit);
  };
  const nameAt = (n: number, way: "date" | "long") =>
    n === last ? "Today" : dayName(days[n]?.day ?? "", way);
  const pickAt = ({ clientX, currentTarget }: PointerEvent<HTMLInputElement>) => {
    const { left, width } = currentTarget.getBoundingClientRect();
    const n = Math.floor(((clientX - left) / width) * days.length);
    pick(days[Math.min(Math.max(n, 0), last)]?.day ?? null);
  };
  return (
    <div className="day-bars-many">
      <p className="day-bars-said">
        <span>
          {nameAt(at, "long")}
          {at === highest && ", the most"} <strong>{said(at)}</strong>
        </span>
        {at !== last && (
          <span>
            Today <strong>{said(last)}</strong>
          </span>
        )}
      </p>
      <div className="day-bars-drawn">
        <div className="day-bars" aria-hidden="true">
          {days.map(({ day }, n) => (
            <div key={day} data-shown={n === at || undefined}>
              <Bar height={heights[n] ?? 0} />
              <span className="day-bar-name">
                {(last - n) % NAMED_EVERY === 0 && nameAt(n, "date")}
              </span>
            </div>
          ))}
        </div>
        <input
          type="range"
          className="day-bars-pick"
          aria-label="Day"
          aria-valuetext={`${nameAt(at, "long")}: ${said(at)}`}
          min={0}
          max={last}
          value={at}
          onChange={({ target }) => pick(days[Number(target.value)]?.day ?? null)}
          onPointerDown={pickAt}
          onPointerMove={pickAt}
          onPointerLeave={({ pointerType }) => {
            if (pointerType === "mouse") pick(null);
          }}
        />
      </div>
    </div>
  );
}
