import { useState } from "react";
import { Checkbox } from "./Checkbox.tsx";
import type { StoryMeta } from "./story-kit.tsx";

export default { title: "Checkbox", component: Checkbox } satisfies StoryMeta;

export const Several = () => {
  const [kept, setKept] = useState<readonly string[]>(["dev server"]);
  return ["dev server", "git", "logs"].map((name) => (
    <Checkbox
      key={name}
      isSelected={kept.includes(name)}
      onChange={(isKept) =>
        setKept((was) => (isKept ? [...was, name] : was.filter((other) => other !== name)))
      }
    >
      {`Keep ${name}`}
    </Checkbox>
  ));
};

export const Disabled = () => (
  <>
    <Checkbox isSelected isDisabled onChange={() => undefined}>
      Keep dev server
    </Checkbox>
    <Checkbox isSelected={false} isDisabled onChange={() => undefined}>
      Keep git
    </Checkbox>
  </>
);

/** A name too long for the line wraps beside the box, which keeps its size. */
export const LongName = () => {
  const [on, setOn] = useState(true);
  return (
    <div style={{ inlineSize: 280 }}>
      <Checkbox isSelected={on} onChange={setOn}>
        Keep tests (node_modules/.bin/vitest --watch --project=web is running)
      </Checkbox>
    </div>
  );
};
