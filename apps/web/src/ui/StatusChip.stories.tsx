import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { StatusChip } from "./StatusChip.tsx";
import { TONES } from "./tone.ts";

export default { title: "StatusChip", component: StatusChip } satisfies StoryMeta;

export const Subtle = () =>
  TONES.map((tone) => (
    <Case key={tone} label={tone}>
      <StatusChip tone={tone} label="In review" />
    </Case>
  ));

export const Solid = () =>
  TONES.map((tone) => (
    <Case key={tone} label={tone}>
      <StatusChip tone={tone} label="In review" variant="solid" />
    </Case>
  ));

/** On the selected row's fill, where a neutral chip's tint would vanish but its outline stays. */
export const OnASelectedRow = () => (
  <div
    style={{ display: "grid", gap: "var(--space-2)", background: "var(--color-surface-selected)" }}
  >
    {TONES.map((tone) => (
      <Case key={tone} label={tone}>
        <StatusChip tone={tone} label="In review" />
      </Case>
    ))}
  </div>
);

export const Leading = () => (
  <>
    <Case label="lamp">
      <StatusChip tone="attention" label="Needs you" lamp="needs-you" />
    </Case>
    <Case label="icon">
      <StatusChip tone="danger" label="CI failed" icon="circle-x" />
    </Case>
  </>
);
