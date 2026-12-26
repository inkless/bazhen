import { useState } from "react";
import { Switch } from "./Switch.tsx";
import type { StoryMeta } from "./story-kit.tsx";

export default { title: "Switch", component: Switch } satisfies StoryMeta;

export const OnAndOff = () => {
  const [sound, setSound] = useState(true);
  const [badge, setBadge] = useState(false);
  return (
    <>
      <Switch label="Play a sound" isSelected={sound} onChange={setSound} />
      <Switch label="Show a badge" isSelected={badge} onChange={setBadge} />
    </>
  );
};

export const WithHelp = () => {
  const [on, setOn] = useState(true);
  return (
    <Switch
      label="Git worktree for each task"
      help="Each task works in its own copy of the code."
      isSelected={on}
      onChange={setOn}
    />
  );
};

/** The help stays as dark as ever, since it may say why. */
export const Disabled = () => (
  <>
    <Switch label="Play a sound" isSelected isDisabled onChange={() => undefined} />
    <Switch
      label="Show a badge"
      help="This browser can't show one."
      isSelected={false}
      isDisabled
      onChange={() => undefined}
    />
  </>
);

/** Words too long for the line wrap beside the track, which keeps its size. */
export const LongWords = () => {
  const [on, setOn] = useState(false);
  return (
    <div style={{ inlineSize: 280 }}>
      <Switch
        label="Tell me when an agent in any of my projects has waited for longer than an hour"
        help="Once for each agent, on every device where notifications are allowed."
        isSelected={on}
        onChange={setOn}
      />
    </div>
  );
};
