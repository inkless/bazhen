import { Lamp } from "./Lamp.tsx";
import { LAMP_STATES } from "./tone.ts";
import { Case, type StoryMeta } from "./story-kit.tsx";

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

/** On the selected row's ground, the strongest a lamp sits on. */
export const OnSelectedRow = () => (
  <div
    data-current
    style={{ display: "grid", gap: "var(--space-8)", background: "var(--color-surface-selected)" }}
  >
    {LAMP_STATES.map((state) => (
      <Case key={state} label={state}>
        <Lamp state={state} label={state.replaceAll("-", " ")} />
      </Case>
    ))}
  </div>
);
