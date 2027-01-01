import type {
  HarnessVerbs,
  PartOf,
  PresetDefinition,
  ReminderText,
  StartText,
  StartTextsResponse,
} from "@bazhen/protocol/web";
import { HarnessId } from "@bazhen/protocol/web";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { type ReactNode, useId } from "react";
import { useHost } from "../../host/hooks.ts";
import { PageHead } from "../../shell/PageHead.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { pathOf, type Route, type StartsPage } from "../../shell/routes.ts";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { useStartForm } from "../../shell/start-form.ts";
import { WayBack, WayBackButton } from "../../shell/WayBack.tsx";
import { NO_PRESET, usePresets } from "../../subjects/presets.ts";
import { useSkill, useSkills } from "../../subjects/skills.ts";
import { useStartTexts } from "../../subjects/start-texts.ts";
import { harnessName } from "../agent/agent.ts";
import { failureOf } from "../../subjects/refusal.ts";
import { FromLink } from "../FromLink.tsx";
import { Fold, Mark, Told } from "./Told.tsx";
import { DocsLink, FilePath, useOwnFile, WhichFile } from "./WhichFile.tsx";
import { grouped } from "./verbs.ts";
import "./presets.css";

const TITLE = "What agents start with";

/** A page of what an agent started now is told. */
export type TodaysPage = Exclude<StartsPage, { of: "agent" }>;

const to = (show: TodaysPage): Route => ({ name: "presets", show });

type Titled = Pick<PresetDefinition, "key" | "title">;

/** What the page `show` is called. */
function titleOf(show: TodaysPage, presets: readonly Titled[]): string {
  if (show.of === "text") return NO_PRESET.standard.title;
  if (show.of === "minimal") return NO_PRESET.minimal.title;
  if (show.of === "own") return "All agents";
  if (show.of === "reminders") return "Reminders";
  if (show.of === "skill") return show.name;
  if (show.of === "preset") {
    return presets.find(({ key }) => key === show.key)?.title ?? show.key;
  }
  const harness = HarnessId.safeParse(show.harness).data;
  return `For ${harness === undefined ? show.harness : harnessName(harness)}`;
}

interface ListProps {
  readonly at: TodaysPage | undefined;
  readonly presets: readonly Titled[];
  /** The harnesses Bazhen starts agents on, which may be fewer than those it has a name for. */
  readonly tools: StartTextsResponse["tools"];
  /** The person's skills, by name. */
  readonly skills: readonly string[];
}

/** Every page there is, in four groups; one with no pages isn't shown. */
function List({ at, presets, tools, skills }: ListProps) {
  const id = useId();
  const groups: readonly [string, readonly TodaysPage[]][] = [
    [
      "Presets",
      // Beside them, as in the start form.
      [
        ...presets.map(({ key }) => ({ of: "preset", key }) as const),
        { of: "text" },
        { of: "minimal" },
      ],
    ],
    ["Shared", [{ of: "own" }, { of: "reminders" }]],
    ["Skills", skills.map((name) => ({ of: "skill", name }))],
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

export const Says = ({ children }: { readonly children: ReactNode }) => (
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
    shared: () => ["Bazhen's text", "How to work with Bazhen"],
    preset: (preset) => [
      preset?.title ?? "The preset",
      preset?.source === "user" ? "Your own preset" : "From Bazhen",
    ],
    folder: () => ["Its own folder", "As the preset names one"],
    own: () => ["All agents", "What you tell them, in AGENTS.md"],
  };

/** What heads the part `of` a text, and says whose it is. */
export const headOf = (of: PartOf, preset: PresetDefinition | undefined) => PARTS[of](preset);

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
      <WhichFile name={`presets/${text.key}.md`} isOwn={preset?.source === "user"}>
        <DocsLink page="presets.md">How to write one</DocsLink>
      </WhichFile>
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

/** The person's own words for every agent, or where to write them. */
function OwnPage({ own }: { readonly own: string }) {
  const name = "AGENTS.md";
  const { isThere } = useOwnFile(name);
  return (
    <>
      <Says>
        What you tell every agent, after Bazhen&apos;s text and the preset. Agents already running
        aren&apos;t told.
      </Says>
      {isThere === false ? (
        <p className="starts-file">
          Nothing yet. Write it in <FilePath name={name} />, or ask an agent to.{" "}
          <DocsLink page="presets.md">More in the docs</DocsLink>
        </p>
      ) : (
        <WhichFile name={name}>
          {isThere === true && own === "" && "It says nothing. "}
          <DocsLink page="presets.md">More in the docs</DocsLink>
        </WhichFile>
      )}
      {own !== "" && (
        <div className="starts-told starts-part">
          <Told pieces={[{ kind: "words", text: own }]} />
        </div>
      )}
    </>
  );
}

/** The few words on Bazhen that a Minimal agent starts with. */
function MinimalPage({ minimal }: { readonly minimal: string }) {
  const name = "prompts/minimal.md";
  const { isThere } = useOwnFile(name);
  return (
    <>
      <Says>{NO_PRESET.minimal.says} It gets no reminders.</Says>
      <WhichFile name={name}>
        {isThere === true && minimal === "" && "It says nothing. "}
        What you write in <code>AGENTS.md</code> is added after it.{" "}
        <DocsLink page="presets.md">How to write one</DocsLink>
      </WhichFile>
      {minimal !== "" && (
        <div className="starts-told starts-part">
          <Told pieces={[{ kind: "words", text: minimal }]} />
        </div>
      )}
    </>
  );
}

interface ReminderPartProps {
  readonly title: string;
  readonly name: string;
  readonly reminder: ReminderText;
}

function ReminderPart({ title, name, reminder }: ReminderPartProps) {
  return (
    <section className="starts-part">
      <h3>{title}</h3>
      <WhichFile name={name} />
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

/** A skill's text, less the front matter, which the page's title and first line say. */
const withoutFront = (text: string) =>
  text.replace(/^---[ \t]*\r?\n[\s\S]*?\r?\n---[ \t]*(?:\r?\n|$)/, "");

/** One of the person's skills, as an agent reads it. */
function SkillPage({ name }: { readonly name: string }) {
  const { read, readAgain } = useSkill(name, useHost().onShown);
  if (read.status === "reading") return <p role="status">Reading the skill…</p>;
  if (read.status === "failed") {
    return (
      <ErrorState
        message={`Couldn't read this text: ${failureOf(read.error)}`}
        onRetry={readAgain}
      />
    );
  }
  const { description, text } = read.answer;
  return (
    <>
      <Says>{description}</Says>
      <WhichFile name={`skills/${name}/SKILL.md`} isOwn>
        <DocsLink page="skills.md">How to write one</DocsLink>
      </WhichFile>
      <div className="starts-told starts-part">
        <Told pieces={[{ kind: "words", text: withoutFront(text) }]} />
      </div>
    </>
  );
}

interface BodyProps {
  readonly show: TodaysPage | undefined;
  readonly texts: StartTextsResponse;
  readonly presets: readonly PresetDefinition[];
  readonly missing: string | undefined;
}

function Body({ show, texts, presets, missing }: BodyProps) {
  if (show === undefined || show.of === "skill") return null;
  if (show.of === "text") {
    return (
      <>
        <Says>
          Every agent gets this but a {NO_PRESET.minimal.title} one; a preset adds its own.{" "}
          <Marked />
        </Says>
        <WhichFile name="prompts/bazhen.md">
          What you write in <code>AGENTS.md</code> is added after it.{" "}
          <DocsLink page="presets.md">How to write one</DocsLink>
        </WhichFile>
        <div className="starts-told starts-part">
          <Told pieces={texts.shared} />
        </div>
      </>
    );
  }
  if (show.of === "minimal") return <MinimalPage minimal={texts.minimal} />;
  if (show.of === "own") return <OwnPage own={texts.own} />;
  if (show.of === "reminders") {
    return (
      <>
        <Says>
          What Bazhen sends an agent as its memory fills up.{" "}
          <DocsLink page="presets.md">More in the docs</DocsLink>
        </Says>
        <div className="starts-told">
          <ReminderPart
            title="Nearly full"
            name="reminders/nearly-full.md"
            reminder={texts.reminders.nearlyFull}
          />
          <ReminderPart
            title="Once it was shortened"
            name="reminders/shortened.md"
            reminder={texts.reminders.shortened}
          />
        </div>
      </>
    );
  }
  if (show.of === "tools") {
    const tools = texts.tools.find(({ harness }) => harness === show.harness);
    return tools === undefined ? <p>Bazhen runs no agents there.</p> : <ToolsPage tools={tools} />;
  }
  const text = texts.presets.find(({ key }) => key === show.key);
  if (text === undefined) return <p>{missing ?? "There is no preset of this name."}</p>;
  const preset = presets.find(({ key }) => key === show.key);
  return <PresetPage key={show.key} text={text} preset={preset} worktree={texts.worktree} />;
}

/**
 * The way back: to the start form where the person came from it, or else to the page they came to
 * these from, or to Settings where they came by an address.
 */
function Back() {
  const toForm = useStartForm();
  if (toForm !== null) return <WayBackButton onPress={toForm}>Start an agent</WayBackButton>;
  return <FromLink />;
}

interface TodaysTextProps {
  readonly texts: ReturnType<typeof useStartTexts>;
  readonly show: TodaysPage | undefined;
  readonly presets: readonly PresetDefinition[];
  /** What is said of a preset there is none of. */
  readonly missing?: string;
}

/** The page `show`, as an agent started now would be told it. */
export function TodaysText({ texts, show, presets, missing }: TodaysTextProps) {
  const { read, readAgain } = texts;
  const book = usePresets(false);
  if (show?.of === "skill") return <SkillPage key={show.name} name={show.name} />;
  if (read.status === "reading") return <p role="status">Reading what agents start with…</p>;
  if (read.status === "failed") {
    return (
      <ErrorState
        message={`Couldn't read what agents start with: ${failureOf(read.error)}`}
        onRetry={() => {
          readAgain();
          book.readAgain();
        }}
      />
    );
  }
  return <Body show={show} texts={read.answer} presets={presets} missing={missing} />;
}

interface StartsLayoutProps {
  /** The page marked in the list; undefined for none of them. */
  readonly at: TodaysPage | undefined;
  readonly presets: readonly Titled[];
  /** What names the tools listed; none are until it is read. */
  readonly texts: ReturnType<typeof useStartTexts>["read"];
  readonly title: string | undefined;
  readonly size: SizeClass;
  readonly back: ReactNode;
  /** The page; a compact window shows the list where there is none. */
  readonly children?: ReactNode;
}

/** The list and a page beside it; a compact window shows one of them. */
export function StartsLayout(props: StartsLayoutProps) {
  const { at, presets, texts, title, size, back, children } = props;
  const isCompact = size === "compact";
  const tools = texts.status === "ready" ? texts.answer.tools : [];
  const skills = useSkills(useHost().onShown).read;
  const names = skills.status === "ready" ? skills.answer.skills.map(({ name }) => name) : [];
  const list = <List at={at} presets={presets} tools={tools} skills={names} />;
  const page = (
    <ScrollPane label={title ?? TITLE}>
      <div className="starts-text">
        {!isCompact && title !== undefined && <h2 className="starts-title">{title}</h2>}
        {children}
      </div>
    </ScrollPane>
  );
  return (
    <article className="starts">
      <PageHead title={(isCompact ? title : undefined) ?? TITLE} back={back} />
      {isCompact ? (
        (children === undefined && <ScrollPane label={TITLE}>{list}</ScrollPane>) || page
      ) : (
        <div className="starts-columns">
          {list}
          {page}
        </div>
      )}
    </article>
  );
}

/**
 * Everything an agent is told as it starts, before any agent is: each preset's text, what every one
 * of them shares, and Bazhen's tools. A compact window shows the list and then the page picked; any
 * other shows both, on the first preset until one is picked.
 */
export function PresetsScreen({ show, size }: { show: TodaysPage | undefined; size: SizeClass }) {
  const { read } = usePresets(true);
  const texts = useStartTexts(useHost().onShown);
  const presets = read.status === "ready" ? read.presets : [];
  const isCompact = size === "compact";
  const first = presets[0];
  const at =
    show ?? (isCompact || first === undefined ? undefined : { of: "preset", key: first.key });
  const isList = isCompact && at === undefined;
  return (
    <StartsLayout
      at={at}
      presets={presets}
      texts={texts.read}
      title={at && titleOf(at, presets)}
      size={size}
      back={isCompact && !isList ? <WayBack to={{ name: "presets" }}>{TITLE}</WayBack> : <Back />}
    >
      {isList ? undefined : <TodaysText texts={texts} show={at} presets={presets} />}
    </StartsLayout>
  );
}
