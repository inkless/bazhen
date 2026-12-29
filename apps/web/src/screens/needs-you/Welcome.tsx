import { Button } from "@bazhen/web-ui/Button.tsx";
import { useBeginning } from "../../shell/beginning.ts";
import { Mark } from "../../shell/Mark.tsx";
import { useNewProject } from "../../shell/new-project.ts";
import { useLaunchers } from "../../subjects/launchers.ts";
import { NoneFound } from "./NoneFound.tsx";
import "./welcome.css";

/** What a Bazhen with nothing in it says: what it does, and the two ways to begin. */
export function Welcome({ headingId }: { headingId: string }) {
  const { startAgent } = useBeginning();
  const newProject = useNewProject();
  const { read, untilReadAgain } = useLaunchers(true);
  const found = read.status === "ready" ? read.noneFound : undefined;
  return (
    <div className="mark-page welcome">
      <Mark />
      <h1 id={headingId}>Welcome to Bazhen</h1>
      <p className="welcome-what">
        Bazhen runs Claude Code, Codex and opencode agents on your computer. They keep working when
        you close this page, and when one needs you, it shows here.
      </p>
      <div className="welcome-ways">
        {startAgent !== null && (
          <Button variant="primary" onPress={startAgent}>
            Start an agent
          </Button>
        )}
        {newProject !== null && <Button onPress={newProject}>New project</Button>}
      </div>
      {found === undefined ? (
        <p className="welcome-note">
          You need Claude Code, Codex or opencode on the computer Bazhen runs on.
        </p>
      ) : (
        <NoneFound found={found} untilReadAgain={untilReadAgain} />
      )}
      <div className="welcome-kinds">
        <p className="welcome-note">
          <b>An agent</b> starts in a folder you choose, in a terminal of its own. It needs no
          project.
        </p>
        <p className="welcome-note">
          <b>A project</b> keeps the agents and tasks of one piece of work together. You can make
          one any time.
        </p>
      </div>
    </div>
  );
}
