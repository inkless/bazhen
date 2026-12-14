import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { Lamp } from "./Lamp.tsx";
import { LAMP_STATES } from "./tone.ts";

export default { title: "Lamp", component: Lamp } satisfies StoryMeta;

export const States = () =>
  LAMP_STATES.map((state) => (
    <Case key={state} label={state}>
      <Lamp state={state} />
    </Case>
  ));

export const Labelled = () =>
  LAMP_STATES.map((state) => (
    <Case key={state} label={state}>
      <Lamp state={state} label={state.replaceAll("-", " ")} />
    </Case>
  ));

/** On the selected row's fill, the darkest surface a lamp sits on. */
export const OnASelectedRow = () => (
  <div
    style={{ display: "grid", gap: "var(--space-2)", background: "var(--color-surface-selected)" }}
  >
    {LAMP_STATES.map((state) => (
      <Case key={state} label={state}>
        <Lamp state={state} label={state.replaceAll("-", " ")} />
      </Case>
    ))}
  </div>
);
