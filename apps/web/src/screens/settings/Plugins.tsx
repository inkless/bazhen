import { Button } from "@bazhen/web-ui/Button.tsx";
import { type RefObject, useEffect, useRef, useState } from "react";
import {
  type PluginRow,
  pluginWaits,
  usePluginActions,
  usePlugins,
} from "../../subjects/plugins.ts";
import { Latest } from "./LatestChanges.tsx";
import { PluginSheet } from "./PluginSheet.tsx";
import { Refused } from "./Try.tsx";
import { ended, partSaid, pluginStanding } from "./plugin-words.ts";
import { when } from "./words.ts";
import { useStop } from "./use-stop.ts";
import "./plugins.css";
import "./parts.css";

const NONE = { problems: [], more: 0, plugins: [], changes: [] };

/**
 * The person's plugins, each with how it stands, and where to put one. The page goes to them where it
 * `isAsked`.
 */
export function Plugins({ isAsked }: { readonly isAsked: boolean }) {
  const read = usePlugins();
  const heading = useRef<HTMLHeadingElement>(null);
  const isDrawn = read.status !== "loading";
  useEffect(() => {
    if (!isAsked || !isDrawn) return;
    heading.current?.focus({ preventScroll: true });
    heading.current?.closest("section")?.scrollIntoView();
  }, [isAsked, isDrawn]);
  if (read.status === "loading") return null;
  const { problems, more, plugins, changes } = read.data ?? NONE;
  const failed = read.status === "error" ? read.error.message : null;
  return (
    <section className="settings-part plugins" aria-labelledby="plugins-heading">
      <h2 ref={heading} id="plugins-heading" tabIndex={-1}>
        Plugins
      </h2>
      <p>
        Folders with scripts of yours, which Bazhen runs as you once you confirm them. One can label
        links, send alerts or make a page.
      </p>
      {failed !== null && (
        <p role="alert" className="settings-problem">
          Your plugins can&apos;t be shown: {failed}
        </p>
      )}
      {problems.map((problem) => (
        <p key={problem} role="alert" className="settings-problem">
          {ended(problem)}
        </p>
      ))}
      {failed === null && problems.length === 0 && plugins.length === 0 && (
        <p>
          There are no plugins. To add one, put its folder in <code>plugins</code>, beside
          config.toml, then press Reload.
        </p>
      )}
      {plugins.length > 0 && (
        <ul className="settings-list">
          {plugins.map((plugin) => (
            <Plugin key={plugin.id} plugin={plugin} heading={heading} />
          ))}
        </ul>
      )}
      {more > 0 && (
        <p>
          {more === 1 ? "1 more waits" : `${more} more wait`} for you. Confirm or remove some of
          those above to see {more === 1 ? "it" : "them"}.
        </p>
      )}
      {changes.length > 0 && <Latest changes={changes} />}
    </section>
  );
}

interface PluginProps {
  readonly plugin: PluginRow;
  /** Takes the focus from a button that goes once it has done its work. */
  readonly heading: RefObject<HTMLElement | null>;
}

function Plugin({ plugin, heading }: PluginProps) {
  const actions = usePluginActions();
  const [isOpen, setOpen] = useState(false);
  const { id: name, title, folder, leadsTo, besideUnused, pages, parts, confirmation } = plugin;
  const lacksPages =
    pages.length === 0 &&
    plugin.problem === null &&
    !plugin.changed.includes("pages") &&
    parts.some((part) => part.name === "page");
  const { said, read } = pluginStanding(plugin);
  const stop = useStop(
    () => actions.stop(name),
    confirmation?.at,
    () => heading.current?.focus(),
  );
  return (
    <li className="settings-entry" data-waits={pluginWaits(plugin)}>
      <h3>{title ?? name}</h3>
      <p className="settings-said">{said}</p>
      <p>
        <code>{name}</code>
        {folder !== null && (
          <>
            , in <code>{folder}</code>
          </>
        )}
        {leadsTo !== null && (
          <>
            , which leads to <code>{leadsTo}</code>
          </>
        )}
      </p>
      {besideUnused && (
        <p>
          The folder <code>plugins/{name}</code> isn&apos;t used, as config.toml names another for
          it.
        </p>
      )}
      {parts.map((part) => (
        <Part key={part.name} part={part} runs={confirmation !== null && plugin.wontRun === null} />
      ))}
      {lacksPages && (
        <p>
          It makes no page yet. Say where in config.toml, as{" "}
          <code>pages = [&quot;website/status.html&quot;]</code> under <code>[plugins.{name}]</code>
          , then press Reload.
        </p>
      )}
      {pages.length > 0 && (
        <p>
          {pages.length === 1 ? "Its page" : "Its pages"}: <Pages pages={pages} />
        </p>
      )}
      <MadeByOthers made={plugin.madeByOthers} />
      <div className="settings-actions">
        {read !== null && (
          <Button
            variant={pluginWaits(plugin) ? "primary" : "secondary"}
            aria-label={`${read}, ${name}`}
            onPress={() => setOpen(true)}
          >
            {read}
          </Button>
        )}
        {confirmation !== null && (
          <Button aria-label={`Stop, ${name}`} isPending={stop.isPending} onPress={stop.start}>
            Stop
          </Button>
        )}
      </div>
      <Refused by={stop.refused} />
      <PluginSheet name={name} title={title ?? name} isOpen={isOpen} onOpenChange={setOpen} />
    </li>
  );
}

const Pages = ({ pages }: { readonly pages: readonly string[] }) =>
  pages.map((page, at) => (
    <span key={page}>
      {at > 0 && ", "}
      <code>{page}</code>
    </span>
  ));

/** Which plugin makes a page that this one names too: each is made by one alone. */
function MadeByOthers({ made }: { readonly made: PluginRow["madeByOthers"] }) {
  const makers = [...new Set(made.map(({ plugin }) => plugin))];
  return makers.map((maker) => {
    const pages = made.filter(({ plugin }) => plugin === maker).map(({ page }) => page);
    return (
      <p key={maker}>
        <Pages pages={pages} /> {pages.length === 1 ? "is" : "are"} made by <code>{maker}</code>,
        which comes first by name.
      </p>
    );
  });
}

interface PartProps {
  readonly part: PluginRow["parts"][number];
  /** Whether Bazhen may run it now. */
  readonly runs: boolean;
}

/** What a part does and how it last ran, and which plugins come before it for the same thing. */
function Part({ part, runs }: PartProps) {
  return (
    <>
      <PartRun part={part} runs={runs} />
      <Behind part={part} />
    </>
  );
}

/** Who gets what this part wants too: one plugin alone sends the alerts, and each link goes to one. */
function Behind({ part: { name, behind } }: Pick<PartProps, "part">) {
  const [first] = behind;
  if (first === undefined) return null;
  if (name === "alerts") {
    return (
      <p>
        <code>{first}</code> sends the alerts, as it is first by name.
      </p>
    );
  }
  const others = behind.map((other, at) => (
    <span key={other}>
      {at > 0 && (at === behind.length - 1 ? " or " : ", ")}
      <code>{other}</code>
    </span>
  ));
  return (
    <p>
      A link that {others} wants too goes there, as {behind.length === 1 ? "it is" : "they are"}{" "}
      first by name.
    </p>
  );
}

/** What a part does, how it last ran, and what it said if that failed. */
function PartRun({ part, runs }: PartProps) {
  const { lastRun } = part;
  const said = partSaid(part);
  if (lastRun === null) {
    return (
      <p>
        {said}
        {runs && " It hasn't run since Bazhen started."}
      </p>
    );
  }
  if (lastRun.problem === null) {
    return (
      <p>
        {said} Last ran {when(lastRun.at)}.
      </p>
    );
  }
  return (
    <>
      <p>
        {said} <span className="plugin-failed">Failed {when(lastRun.at)}:</span>
      </p>
      <pre className="shown-text">{lastRun.problem}</pre>
    </>
  );
}
