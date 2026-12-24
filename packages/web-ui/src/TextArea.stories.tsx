import { useState } from "react";
import { Case, type StoryMeta } from "./story-kit.tsx";
import { TextArea } from "./TextArea.tsx";

export default { title: "TextArea", component: TextArea } satisfies StoryMeta;

function Field({
  label,
  initial,
  isReadOnly = false,
}: {
  label: string;
  initial: string;
  isReadOnly?: boolean;
}) {
  const [value, setValue] = useState(initial);
  return <TextArea label={label} value={value} onChange={setValue} isReadOnly={isReadOnly} />;
}

export const States = () => (
  <>
    <Case label="empty">
      <Field label="Your answer to api" initial="" />
    </Case>
    <Case label="with text">
      <Field label="Your answer to reviewer" initial={"Keep both.\nMark the one from the phone."} />
    </Case>
    <Case label="read only">
      <Field label="Your answer to docs" initial="Yes, go ahead." isReadOnly />
    </Case>
    <Case label="a name with nowhere to break">
      <Field label={`Your answer to ${"x".repeat(200)}`} initial="" />
    </Case>
  </>
);
