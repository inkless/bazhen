import type { NameOrNone } from "@bazhen/protocol/web";
import { useState } from "react";
import type { Project } from "../../shell/project.tsx";

/** What is chosen, and what a start in it gives. */
interface Chosen {
  /** Undefined only where the projects weren't read as the form opened, which starts in none. */
  readonly choice: Project | undefined;
  /** Where it starts, unless the person asked for another folder. */
  readonly folder: string | undefined;
}

const chosenAs = (choice: Project | undefined): Chosen => ({
  choice,
  folder: choice?.isNone === false ? choice.folder : undefined,
});

/** One object for all, as the default name is asked for again when what asks for it changes. */
const IN_NONE: NameOrNone = { none: true };

/** The project chosen, `first` until the person chooses. */
export function useProjectChoice(first: Project | undefined) {
  const [chosen, setChosen] = useState(() => chosenAs(first));
  const { choice } = chosen;
  const isNone = choice === undefined || choice.isNone;
  // None is asked for too, or the start would be in the project its folder is in.
  const project: NameOrNone = isNone ? IN_NONE : choice.name;
  return {
    ...chosen,
    isNone,
    project,
    choose: (next: Project) => setChosen(chosenAs(next)),
    /** Lets the person give another folder than the project's. */
    forgetFolder: () => setChosen((now) => ({ ...now, folder: undefined })),
  };
}
