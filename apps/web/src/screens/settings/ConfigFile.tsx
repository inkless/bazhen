import { Button } from "@bazhen/web-ui/Button.tsx";
import { type Ref, type RefObject, use, useEffect, useId, useRef, useState } from "react";
import { ConfigAskContext } from "../../shell/frame.ts";
import {
  type ConfigFile as Config,
  type ConfigMistake,
  useConfigFile,
  useReloadConfig,
} from "../../subjects/config.ts";
import { messageOf } from "./program-words.ts";

/** What came of the last Reload here: whether the file was applied, or why it wasn't asked. */
type Reloaded = "pending" | { readonly applied: boolean } | { readonly why: string };

/**
 * That config.toml has a mistake or can't be read, with a way to `part`, which says more far below.
 * Only where it was so as the page was drawn: one found by a Reload is said beside it, and a line
 * put in up here would move the button from under the press.
 */
export function ConfigProblem({ part }: { readonly part: RefObject<HTMLElement | null> }) {
  const config = useConfigFile();
  const problem = config.status === "ready" ? problemOf(config.data) : null;
  const [wasWrong, setWasWrong] = useState<boolean | null>(null);
  if (wasWrong === null && config.status === "ready") setWasWrong(problem !== null);
  if (wasWrong !== true || problem === null) return null;
  const show = () => {
    part.current?.focus({ preventScroll: true });
    part.current?.scrollIntoView();
  };
  return (
    <p className="settings-problem">
      config.toml {problem}, so its last change isn't in effect.{" "}
      <Button variant="link" aria-label="Show config.toml" onPress={show}>
        Show
      </Button>
    </p>
  );
}

/** Reload, and what of config.toml doesn't count since the daemon last read it. */
export function ConfigFile({ ref }: { readonly ref?: Ref<HTMLElement> }) {
  const id = useId();
  const config = useConfigFile();
  const reload = useReloadConfig();
  const [reloaded, setReloaded] = useState<Reloaded | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const ask = use(ConfigAskContext);
  const send = () => {
    reload().then(
      (applied) => setReloaded({ applied }),
      (error: unknown) => setReloaded({ why: messageOf(error) }),
    );
  };
  const press = () => {
    setReloaded("pending");
    send();
  };
  // Asked for from Go to or the desktop app's menu, it goes as if Reload was pressed here.
  const isAsked = ask?.isAsked === true;
  const [wasAsked, setWasAsked] = useState(false);
  if (isAsked !== wasAsked) {
    setWasAsked(isAsked);
    if (isAsked) setReloaded("pending");
  }
  useEffect(() => {
    if (!isAsked) return;
    ask?.take();
    heading.current?.closest("section")?.scrollIntoView();
    send();
  });
  const read = config.status === "ready" ? config.data : null;
  const wrong = read === null ? null : wrongIn(read);
  const came = reloaded === "pending" ? null : reloaded;
  const applied = came !== null && "applied" in came && came.applied && wrong === null;
  return (
    <section ref={ref} tabIndex={-1} aria-labelledby={`${id}-name`} className="settings-item">
      <h2 ref={heading} id={`${id}-name`}>
        config.toml
      </h2>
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
          another computer are turned on above, under Computers.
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

/** What is wrong with the file, after its name, or null: any of it kept the whole file from counting. */
function problemOf({ unread, mistakeCount: count }: Config): string | null {
  if (unread) return "can't be read";
  if (count === 0) return null;
  return count === 1 ? "has a mistake" : `has ${count} mistakes`;
}

/** Why the daemon applied nothing of the file when it last read it, if it didn't. */
function wrongIn(config: Config) {
  const { unread, mistakes, mistakeCount: count } = config;
  const problem = problemOf(config);
  if (problem === null) return null;
  if (unread) {
    return (
      <>
        config.toml {problem}, so nothing changed. Run <code>bazhen config apply</code> to see why.
      </>
    );
  }
  const [first] = mistakes;
  const only = count === 1 && first !== undefined ? placeOf(first) : [];
  const at = only.map((place) => `${first?.line === null ? " in" : " on"} ${place}`);
  const where = count === 1 ? "" : listed(mistakes.flatMap(placeOf), count - mistakes.length);
  return (
    <>
      config.toml {problem}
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
