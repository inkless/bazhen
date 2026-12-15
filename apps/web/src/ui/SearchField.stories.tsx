import { useState } from "react";
import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { SearchField } from "./SearchField.tsx";

export default { title: "SearchField", component: SearchField } satisfies StoryMeta;

function Field({
  label,
  initial,
  hideLabel,
}: {
  label: string;
  initial: string;
  hideLabel?: true;
}) {
  const [value, setValue] = useState(initial);
  return (
    <SearchField
      label={label}
      {...(hideLabel && { hideLabel })}
      value={value}
      onChange={setValue}
      placeholder="Action or key"
    />
  );
}

export const States = () => (
  <>
    <Case label="empty">
      <Field label="Filter shortcuts" initial="" />
    </Case>
    <Case label="with text">
      <Field label="Filter agents" initial="shell" />
    </Case>
    <Case label="label read out, not drawn">
      <Field label="Filter tasks" initial="" hideLabel />
    </Case>
  </>
);
