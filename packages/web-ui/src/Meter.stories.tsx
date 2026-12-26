import { Meter } from "./Meter.tsx";
import { TONES } from "./tone.ts";
import { Case, type StoryMeta } from "./story-kit.tsx";

export default { title: "Meter", component: Meter } satisfies StoryMeta;

export const Tones = () =>
  TONES.map((tone) => (
    <Case key={tone} label={tone}>
      <Meter value={41} tone={tone} label="Context used" />
    </Case>
  ));

export const Ends = () =>
  [0, 1, 99, 100].map((value) => (
    <Case key={value} label={String(value)}>
      <Meter value={value} tone="neutral" label="Context used" />
    </Case>
  ));

/** On the selected row's fill, where the track must still show. */
export const OnSelectedRow = () => (
  <div
    data-current
    style={{ display: "grid", gap: "var(--space-8)", background: "var(--color-surface-selected)" }}
  >
    {(["neutral", "caution", "attention"] as const).map((tone) => (
      <Case key={tone} label={tone}>
        <Meter value={85} tone={tone} label="Context used" />
      </Case>
    ))}
  </div>
);
