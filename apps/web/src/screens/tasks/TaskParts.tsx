import type { ReactNode } from "react";
import {
  About,
  AboutLine,
  Agents,
  Asked,
  Links,
  Notes,
  Result,
  type Shown,
  Subtasks,
} from "./TaskSections.tsx";

export type TaskPartsProps = Shown & {
  title: ReactNode;
  /** The files in its folder; left out where they aren't read. */
  files?: ReactNode;
  /** Only those in the text, or those in the column beside it; left out where all are in one. */
  only?: "text" | "side";
  /** Drawn after the title: what an agent's Details say of its part in the task. */
  children?: ReactNode;
};

/**
 * What is shown of a task, in the one order it has on its page, however wide, and in an agent's
 * Details, which leave out the agent.
 */
export function TaskParts({ title, files, only, children, ...shown }: TaskPartsProps) {
  const isText = only !== "side";
  const isSide = only !== "text";
  const { card } = shown.task;
  return (
    <>
      {isText && (
        <div className="task-page-top">
          {title}
          {isSide && <AboutLine {...shown} />}
        </div>
      )}
      {only === "side" && <About {...shown} />}
      {isText && children}
      {isText && card.state !== "open" && <Result {...shown} />}
      {isText && <Links {...shown} />}
      {isSide && shown.to === undefined && <Agents {...shown} />}
      {isText && <Asked {...shown} />}
      {isText && <Subtasks key={card.id} {...shown} />}
      {isSide && files}
      {isText && <Notes {...shown} />}
    </>
  );
}
