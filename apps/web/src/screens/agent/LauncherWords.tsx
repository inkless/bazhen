import type { ListedLauncher } from "@bazhen/protocol/web";
import "./agent.css";

/** `word` as a shell would take it: quoted if it holds more than letters, digits and a few signs. */
const typed = (word: string) =>
  /^[\w%+,\-./:=@]+$/u.test(word) ? word : `'${word.replaceAll("'", `'\\''`)}'`;

/** The command a launcher runs, as it is typed, so no two read the same. */
export const CommandOf = ({ launcher }: { launcher: ListedLauncher }) => (
  <code className="launcher-command">{launcher.command.map(typed).join(" ")}</code>
);

/**
 * Whether a start of the person's through `launcher` would be their first as it is now, from which
 * on agents can start others through it too.
 */
export const isFirstStart = (launcher: ListedLauncher | null): launcher is ListedLauncher =>
  launcher !== null && launcher.problem === null && launcher.started !== "yes";

/** What `action` does beyond the start, where it is the first through `launcher`. */
export function FirstStart({ launcher, action }: { launcher: ListedLauncher; action: string }) {
  if (launcher.started !== "changed") {
    return (
      <>
        {action} runs <CommandOf launcher={launcher} />, and your agents can use it too.
      </>
    );
  }
  return (
    <>
      The launcher {launcher.name} has changed since you last started it. {action} now runs{" "}
      <CommandOf launcher={launcher} />, and your agents can use it too.
    </>
  );
}
