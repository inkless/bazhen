import type { ListedLauncher } from "@bazhen/protocol/web";
import "./agent.css";

/** `word` as a shell would take it: quoted if it holds more than letters, digits and a few signs. */
const typed = (word: string) =>
  /^[\w%+,\-./:=@]+$/u.test(word) ? word : `'${word.replaceAll("'", `'\\''`)}'`;

/** A command, as it is typed, so no two read the same. */
export const CommandOf = ({ command }: { command: readonly string[] }) => (
  <code className="launcher-command">{command.map(typed).join(" ")}</code>
);

/**
 * Whether a start of the person's through `launcher` would be their first as it is now.
 */
export const isFirstStart = (launcher: ListedLauncher | null): launcher is ListedLauncher =>
  launcher !== null && launcher.problem === null && launcher.started !== "yes";

interface FirstStartProps {
  launcher: ListedLauncher;
  action: string;
  /** What `action` runs, where that isn't the launcher's own command. */
  command?: readonly string[];
}

/** What `action` does beyond the start, where it is the first through `launcher`. */
export function FirstStart({ launcher, action, command = launcher.command }: FirstStartProps) {
  // A start allows the launcher as it is, and with it what connecting runs.
  const connects = launcher.connect !== undefined && command === launcher.command && (
    <>
      {" "}
      Connect, when you press it, runs <CommandOf command={launcher.connect} />.
    </>
  );
  if (launcher.started !== "changed") {
    return (
      <>
        {action} runs <CommandOf command={command} />.{connects}
      </>
    );
  }
  return (
    <>
      The launcher {launcher.name} has changed since you last started it. {action} now runs{" "}
      <CommandOf command={command} />.{connects}
    </>
  );
}
