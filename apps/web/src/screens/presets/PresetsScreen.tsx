import type {
  HarnessVerbs,
  PartOf,
  PresetDefinition,
  ReminderText,
  StartText,
  StartTextsResponse,
} from "@bazhen/protocol/web";
import { HarnessId } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { type ReactNode, useId } from "react";
import { useHost } from "../../host/hooks.ts";
import { RouteLink } from "../../shell/router.tsx";
import { pathOf, type Route, type StartsPage } from "../../shell/routes.ts";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { useStartForm } from "../../shell/start-form.ts";
import { usePresets } from "../../subjects/presets.ts";
import { useStartTexts } from "../../subjects/start-texts.ts";
import { harnessName } from "../agent/agent.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { Fold, Mark, Told } from "./Told.tsx";
import { grouped } from "./verbs.ts";
import "./presets.css";

const TITLE = "What agents start with";

const to = (show: StartsPage): Route => ({ name: "presets", show });

type Titled = Pick<PresetDefinition, "key" | "title">;

/** What the page `show` is called. */
function titleOf(show: StartsPage, presets: readonly Titled[]): string {
  if (show.of === "text") return "Shared text";
  if (show.of === "reminders") return "Reminders";
  if (show.of === "preset") {
    return presets.find(({ key }) => key === show.key)?.title ?? show.key;
  }
  const harness = HarnessId.safeParse(show.harness).data;
  return `For ${harness === undefined ? show.harness : harnessName(harness)}`;
}

interface ListProps {
  readonly at: StartsPage | undefined;
  readonly presets: readonly Titled[];
  /** The harnesses Bazhen starts agents on, which may be fewer than those it has a name for. */
  readonly tools: StartTextsResponse["tools"];
}

/** Every page there is, in three groups; one with no pages isn't shown. */
function List({ at, presets, tools }: ListProps) {
  const id = useId();
  const groups: readonly [string, readonly StartsPage[]][] = [
    ["Presets", presets.map(({ key }) => ({ of: "preset", key }))],
    ["For every preset", [{ of: "text" }, { of: "reminders" }]],
    ["Bazhen's tools", tools.map(({ harness }) => ({ of: "tools", harness }))],
  ];
  const listed = groups.filter(([, pages]) => pages.length > 0);
  const shown = at && pathOf(to(at));
  return (
    <nav className="starts-list" aria-label={TITLE}>
      {listed.map(([title, pages], i) => (
        <section key={title} aria-labelledby={`${id}-${i}`}>
          <h2 id={`${id}-${i}`}>{title}</h2>
          {pages.map((page) => {
            const path = pathOf(to(page));
            return (
              <RouteLink key={path} to={to(page)} isWithin={path === shown}>
                {titleOf(page, presets)}
              </RouteLink>
            );
          })}
        </section>
      ))}
    </nav>
  );
}

const Says = ({ children }: { readonly children: ReactNode }) => (
  <p className="starts-says">{children}</p>
);

const Marked = () => (
  <>
    Bazhen fills in what is <Mark>marked</Mark>.
  </>
);

/** What heads each part of a preset's text, and says whose it is. */
const PARTS: Readonly<Record<PartOf, (preset: PresetDefinition | undefined) => [string, string]>> =
  {
    shared: () => ["Shared by every preset", "How to work with Bazhen"],
    preset: (preset) => [
      preset?.title ?? "The preset",
      preset?.source === "user" ? "Your own preset" : "From Bazhen",
    ],
    folder: () => ["Its own folder", "As the preset names one"],
  };

interface PresetPageProps {
  readonly text: StartText;
  readonly preset: PresetDefinition | undefined;
  readonly worktree: StartTextsResponse["worktree"];
}

function PresetPage({ text, preset, worktree }: PresetPageProps) {
  return (
    <>
      <Says>
        The same for every agent started as {preset?.title ?? text.key}. <Marked />
      </Says>
      <div className="starts-told">
        {text.parts.map(({ of, pieces }, i) => {
          const [title, says] = PARTS[of](preset);
          return (
            <Fold key={i} title={title} says={says} pieces={pieces} isOpen={of !== "shared"} />
          );
        })}
        <Fold
          title="Its worktree"
          says="Only for an agent given one"
          pieces={worktree}
          fills="the folder and the branch"
        >
          <p className="starts-says">
            These are the words for a new worktree, and may go on with what was copied into it. An
            agent given one that was there before is told so instead.
          </p>
        </Fold>
      </div>
    </>
  );
}

function ReminderPart({ title, reminder }: { title: string; reminder: ReminderText }) {
  return (
    <section className="starts-part">
      <h3>{title}</h3>
      {reminder.kind === "sent" && <Told pieces={[{ kind: "words", text: reminder.text }]} />}
      {reminder.kind === "off" && <p>Off: your file for it is blank.</p>}
      {reminder.kind === "unusable" && <p>Not sent, as your file can't be used: {reminder.why}.</p>}
    </section>
  );
}

function ToolsPage({ tools: { harness, opening, verbs } }: { readonly tools: HarnessVerbs }) {
  const name = harnessName(harness);
  return (
    <>
      <Says>
        The Bazhen commands an agent in {name} runs without asking you. Bazhen gives them this list
        itself, so it is exact.
      </Says>
      <ul className="starts-told starts-verbs">
        {grouped(verbs).map((group) => (
          <li key={group.about}>
            <b>{group.about}</b>
            <span>{group.verbs}</span>
            {group.reading !== undefined && (
              <span>
                In a mode that only reads: {group.reading === "" ? "none" : group.reading}
              </span>
            )}
          </li>
        ))}
      </ul>
      {opening != null && (
        <section className="starts-opening">
          <h3>What {name} is told before the text</h3>
          <div className="starts-told starts-part">
            <Told pieces={[{ kind: "words", text: opening }]} />
          </div>
        </section>
      )}
    </>
  );
}

interface BodyProps {
  readonly show: StartsPage;
  readonly texts: StartTextsResponse;
  readonly presets: readonly PresetDefinition[];
}

function Body({ show, texts, presets }: BodyProps) {
  if (show.of === "text") {
    return (
      <>
        <Says>
          How to work with Bazhen, for every preset. <Marked />
        </Says>
        <div className="starts-told starts-part">
          <Told pieces={texts.shared} />
        </div>
      </>
    );
  }
  if (show.of === "reminders") {
    return (
      <>
        <Says>What Bazhen sends an agent as its memory fills up.</Says>
        <div className="starts-told">
          <ReminderPart title="Nearly full" reminder={texts.reminders.nearlyFull} />
          <ReminderPart title="Once it was shortened" reminder={texts.reminders.shortened} />
        </div>
      </>
    );
  }
  if (show.of === "tools") {
    const tools = texts.tools.find(({ harness }) => harness === show.harness);
    return tools === undefined ? <p>Bazhen runs no agents there.</p> : <ToolsPage tools={tools} />;
  }
  const text = texts.presets.find(({ key }) => key === show.key);
  if (text === undefined) return <p>There is no preset of this name.</p>;
  const preset = presets.find(({ key }) => key === show.key);
  return <PresetPage key={show.key} text={text} preset={preset} worktree={texts.worktree} />;
}

/** The way back: to the start form where the person came from it, or else to Settings. */
function Back() {
  const toForm = useStartForm();
  if (toForm !== null) {
    return (
      <Button size="sm" icon="arrow-left" onPress={toForm}>
        Start an agent
      </Button>
    );
  }
  return <BackTo route={{ name: "settings" }}>Settings</BackTo>;
}

const BackTo = ({ route, children }: { readonly route: Route; readonly children: ReactNode }) => (
  <RouteLink to={route} className="starts-back">
    <Icon name="arrow-left" size="sm" />
    {children}
  </RouteLink>
);

/**
 * Everything an agent is told as it starts, before any agent is: each preset's text, what every one
 * of them shares, and Bazhen's tools. A compact window shows the list and then the page picked; any
 * other shows both, on the first preset until one is picked.
 */
export function PresetsScreen({ show, size }: { show: StartsPage | undefined; size: SizeClass }) {
  const { read, readAgain } = useStartTexts(useHost().onShown);
  const book = usePresets(true);
  const presets = book.read.status === "ready" ? book.read.presets : [];
  const isCompact = size === "compact";
  const first = presets[0];
  const at =
    show ?? (isCompact || first === undefined ? undefined : { of: "preset", key: first.key });
  const title = at && titleOf(at, presets);
  const failed = read.status === "failed" ? read.error : undefined;
  const page = (
    <ScrollPane label={title ?? TITLE}>
      <div className="starts-text">
        {!isCompact && title !== undefined && <h2 className="starts-title">{title}</h2>}
        {read.status === "reading" && <p role="status">Reading what agents start with…</p>}
        {failed !== undefined && (
          <ErrorState
            message={`Couldn't read what agents start with. ${failureOf(failed)}`}
            onRetry={() => {
              readAgain();
              book.readAgain();
            }}
          />
        )}
        {read.status === "ready" && at && <Body show={at} texts={read.texts} presets={presets} />}
      </div>
    </ScrollPane>
  );
  const tools = read.status === "ready" ? read.texts.tools : [];
  const list = <List at={at} presets={presets} tools={tools} />;
  if (!isCompact) {
    return (
      <article className="starts">
        <header className="starts-head">
          <Back />
          <h1>{TITLE}</h1>
        </header>
        <div className="starts-columns">
          {list}
          {page}
        </div>
      </article>
    );
  }
  return (
    <article className="starts">
      <header className="starts-head">
        {at === undefined ? <Back /> : <BackTo route={{ name: "presets" }}>{TITLE}</BackTo>}
        <h1>{title ?? TITLE}</h1>
      </header>
      {at === undefined ? <ScrollPane label={TITLE}>{list}</ScrollPane> : page}
    </article>
  );
}
