import { Button } from "@bazhen/web-ui/Button.tsx";
import { useState } from "react";
import {
  type ConfigFile as Config,
  type ConfigMistake,
  useConfigFile,
  useReloadConfig,
} from "../../subjects/config.ts";
import { messageOf } from "./program-words.ts";

/** What came of the last Reload here: whether the file was applied, or why it wasn't asked. */
type Reloaded = "pending" | { readonly applied: boolean } | { readonly why: string };

/** Reload, and what of config.toml doesn't count since the daemon last read it. */
export function ConfigFile() {
  const config = useConfigFile();
  const reload = useReloadConfig();
  const [reloaded, setReloaded] = useState<Reloaded | null>(null);
  const press = () => {
    setReloaded("pending");
    reload().then(
      (applied) => setReloaded({ applied }),
      (error: unknown) => setReloaded({ why: messageOf(error) }),
    );
  };
  const read = config.status === "ready" ? config.data : null;
  const wrong = read === null ? null : wrongIn(read);
  const came = reloaded === "pending" ? null : reloaded;
  const applied = came !== null && "applied" in came && came.applied && wrong === null;
  return (
    <section className="settings-item">
      <h2>config.toml</h2>
      <p>Bazhen reads config.toml when it starts and when you press Reload.</p>
      {read !== null && (
        <div className="settings-actions">
          <Button
            aria-label="Reload config.toml"
            isPending={reloaded === "pending"}
            onPress={press}
          >
            Reload
          </Button>
        </div>
      )}
      {came !== null && "why" in came && (
        <p role="alert" className="settings-problem">
          {came.why}
        </p>
      )}
      {wrong !== null && (
        <p role="alert" className="settings-problem">
          {wrong}
        </p>
      )}
      {read?.unused.includes("computers") === true && (
        <p>
          <code>[computers]</code> does nothing any more, so you can delete it. Messages with
          another computer are turned on below, under Computers.
        </p>
      )}
      <div role="status">{read !== null && <Standing config={read} applied={applied} />}</div>
    </section>
  );
}

/** That a Reload was `applied`, and what waits for a restart. */
function Standing({ config, applied }: { config: Config; applied: boolean }) {
  const { waiting, waitingCount } = config;
  if (waitingCount === 0) return applied && <p>Reloaded: config.toml is in effect.</p>;
  const names = waiting.map(({ setting }) => setting);
  return (
    <p>
      {applied && "Reloaded. "}
      {waitingCount === 1 ? "This change takes" : "These changes take"} effect after a restart:{" "}
      {listed(names, waitingCount - waiting.length)}.
    </p>
  );
}

/** Why the daemon applied nothing of the file when it last read it, if it didn't. */
function wrongIn({ unread, mistakes, mistakeCount: count }: Config) {
  if (unread) {
    return (
      <>
        config.toml can't be read, so nothing changed. Run <code>bazhen config apply</code> to see
        why.
      </>
    );
  }
  if (count === 0) return null;
  const [first] = mistakes;
  const only = count === 1 && first !== undefined ? placeOf(first) : [];
  const at = only.map((place) => `${first?.line === null ? " in" : " on"} ${place}`);
  const where = count === 1 ? "" : listed(mistakes.flatMap(placeOf), count - mistakes.length);
  return (
    <>
      config.toml has {count === 1 ? "a mistake" : `${count} mistakes`}
      {at}, so nothing changed{where === "" ? "" : `: ${where}`}. Run{" "}
      <code>bazhen config check</code> to see what's wrong, then fix {count === 1 ? "it" : "them"}{" "}
      and press Reload.
    </>
  );
}

/** Where a mistake is, in words; none for one that is in no line and no setting. */
function placeOf({ line, setting }: ConfigMistake): string[] {
  if (line === null) return setting === null ? [] : [setting];
  return [setting === null ? `line ${line}` : `line ${line} (${setting})`];
}

const listed = (names: readonly string[], more: number) =>
  [...names, ...(more > 0 && names.length > 0 ? [`and ${more} more`] : [])].join(", ");
