import type { PageDecisions } from "@bazhen/protocol/web";
import type { NotebookFolder } from "../../subjects/task-files.ts";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type Serve, wireId } from "../../subjects/subjects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { NOW, ago, fleetBody, tasksBody, wireAgent } from "../fleet/fleet.fixture.ts";
import { useSizeClass } from "../../shell/size.ts";
import { MeansContext } from "./charts/charts.ts";
import { meansOf } from "./charts/frame.ts";
import { NotebookFileScreen } from "./NotebookFileScreen.tsx";
import {
  ASKING,
  ASKS,
  CHARTS,
  CHARTS_IN_HTML,
  PAGE,
  PICTURE,
  PLAN,
  fileAt,
  shelving,
} from "./task-files.fixture.ts";

export default { title: "File in the notebook", component: NotebookFileScreen } satisfies StoryMeta;

const FILES = [
  fileAt("plan.md", { modifiedAt: ago(240) }),
  fileAt("notes.md", { bytes: 6_540 }),
  fileAt("handoff.md", { bytes: 3_080 }),
  fileAt("files/compare.html", { bytes: 812 }),
  fileAt("files/shots.html", { bytes: 1_204 }),
  fileAt("decide.html", { bytes: 1_620 }),
  fileAt("files/archive.html", { bytes: 14_680_064 }),
  fileAt("shots.md", { bytes: 402 }),
  fileAt("charts.md", { bytes: 2_310 }),
  fileAt("charts.html", { bytes: 1_480 }),
  fileAt("files/before.png", { bytes: PICTURE.size, modifiedAt: ago(7200) }),
  fileAt("files/after.png", { bytes: 40 }),
  fileAt("files/before-and-after-the-second-try/a-comparison-of-three-carts.md", { bytes: 90 }),
  fileAt("scratch/cart.db", { bytes: 12_288 }),
  fileAt("scratch/run.log", { bytes: 1_468_006, modifiedAt: ago(10_800) }),
  fileAt("scratch/totals.csv", { bytes: 96 }),
];
const TEXTS = {
  "plan.md": PLAN,
  "charts.md": CHARTS,
  "charts.html": CHARTS_IN_HTML,
  "files/shots.html": `<style>body { font: 16px/1.5 system-ui; margin: 24px } img { max-width: 100% }</style>
<h1>The cart, before</h1><p>As the page is now.</p><img src="before.png" alt="An empty cart">
<h2>After</h2><img src="after.png" alt="The cart as it was"><p>That one was cut short.</p>
<h2>Another task's</h2><img src="../../LK-90/cart.png" alt="The cart of another task">`,
  "shots.md":
    "# The cart, before and after\n\nAs the page is now:\n\n![An empty cart](files/before.png)\n\n" +
    "And as it will be:\n\n![The cart as it was](files/after.png)\n\nThat one was cut short.\n\n" +
    "Another task's:\n\n![The cart of another task](../LK-90/cart.png)\n",
  "files/before.png": PICTURE,
  "files/after.png": PICTURE.slice(0, 40),
  "scratch/cart.db": "SQLite format 3\0",
  "files/compare.html": PAGE,
  "decide.html": ASKING,
  "files/before-and-after-the-second-try/a-comparison-of-three-carts.md":
    "# Three carts\n\nThe second keeps what was in it.\n",
  "scratch/totals.csv": "payment,before,after\nsettled,0,0\nrefused,0,3\n",
};

const OF = { project: "larkspur", below: "tasks/LK-214", path: "projects/larkspur/tasks/LK-214" };

/** Another task's folder, which a page may take a picture from. */
const THEIRS = shelving(
  [fileAt("cart.png", { address: "projects/larkspur/tasks/LK-90/cart.png", bytes: PICTURE.size })],
  { "cart.png": PICTURE },
);

/** What is asked of either folder. */
const answering = (over: Partial<NotebookFolder> = {}, asked: PageDecisions["asked"] = []) => {
  const of = { ...OF, ...over };
  const files = FILES.map((file) => ({
    ...file,
    address: file.address.replace("tasks/LK-214", of.path),
  }));
  const ours = shelving(files, TEXTS, of);
  return (path: string) => {
    const page = path.split("/v1/notebook-decisions/")[1];
    if (page !== undefined) return { ...ASKS, address: page, asked };
    if (path === "/v1/notebook-answers") return { messageId: wireId("msg", 1) };
    return (path.includes("/LK-90/") ? THEIRS : ours)(path);
  };
};

/** Two agents of the project, the first on the page's task if `isHeld`. */
const agents =
  (isHeld: boolean): Serve =>
  ({ view }) => {
    if (view === "work.assignments") {
      return { body: tasksBody(isHeld ? { 1: "Keep the cart" } : {}) };
    }
    const names = ["LK-214", "LK-lead"];
    return {
      body: fleetBody(names.map((name, n) => wireAgent(n + 1, { name, project: "larkspur" }))),
    };
  };

type ShownProps = {
  path: string;
  over?: Partial<NotebookFolder>;
  serve?: Serve;
  asked?: PageDecisions["asked"];
};

const Shown = ({ path, over, serve, asked }: ShownProps) => (
  <FakeApp answer={answering(over, asked)} {...(serve && { serve })}>
    <div style={{ display: "flex", flexDirection: "column", height: "90vh" }}>
      <NotebookFileScreen
        path={`${over?.path ?? OF.path}/${path}`}
        size={useSizeClass()}
        now={NOW}
      />
    </div>
  </FakeApp>
);

/** A page of Markdown, with a part of each kind that is drawn. */
export const Markdown = () => <Shown path="plan.md" />;

/** A page of HTML, in a frame that runs and loads nothing. */
export const Html = () => <Shown path="files/compare.html" />;

/** A page that asks for decisions, answered beside it, to the agent on its task. */
export const Decisions = () => <Shown path="decide.html" serve={agents(true)} />;

/** One whose task no agent is on, so the person says who gets the answers. */
export const DecisionsForAnyone = () => <Shown path="decide.html" serve={agents(false)} />;

/** The question of the agent `n` in Needs you about the page, with those `answered` since. */
const askedBy = (n: number, ...answered: number[]) => ({
  attentionId: wireId("attn", n),
  agentId: wireId("agent", n),
  answered: ASKS.decisions.filter((one) => answered.includes(one.number)).map((one) => one.shown),
});

/** One an agent asked about, with two of its decisions answered from elsewhere. */
export const DecisionsAskedAbout = () => (
  <Shown path="decide.html" serve={agents(true)} asked={[askedBy(1, 1, 2)]} />
);

/** One an agent asked about, of which nothing is left to answer. */
export const NothingLeftToDecide = () => (
  <Shown path="decide.html" serve={agents(true)} asked={[askedBy(1, 1, 2, 3)]} />
);

/** A web page too large to show, and the way to it in the browser. */
export const HtmlTooLarge = () => <Shown path="files/archive.html" />;

/** Markdown with a picture beside it, one that is damaged, and one of another folder. */
export const MarkdownPictures = () => <Shown path="shots.md" />;

const charts = meansOf(() => import("virtual:bazhen/chart-drawer"));

/** Markdown with charts, wide ones too, and those that are shown as their text. */
export const MarkdownCharts = () => (
  <MeansContext value={charts}>
    <Shown path="charts.md" />
  </MeansContext>
);

/** A web page with charts, each in its own place, one of them with a mistake. */
export const HtmlCharts = () => (
  <MeansContext value={charts}>
    <Shown path="charts.html" />
  </MeansContext>
);

/** HTML with a picture beside it and one of another folder written in, and one that is damaged left out. */
export const HtmlPictures = () => <Shown path="files/shots.html" />;

/** A name too long for a narrow room, where it is cut. */
export const LongName = () => (
  <Shown path="files/before-and-after-the-second-try/a-comparison-of-three-carts.md" />
);

/** Any other text, as it is; the list may not be whole. */
export const Text = () => <Shown path="scratch/totals.csv" over={{ more: true }} />;

/** A picture, which stands still here, as less motion is asked for. */
export const Picture = () => <Shown path="files/before.png" />;

/** A picture that ends before anything of it can be drawn. */
export const BrokenPicture = () => <Shown path="files/after.png" />;

/** One that is neither text nor a picture. */
export const Neither = () => <Shown path="scratch/cart.db" />;

/** One larger than is read of a text, which is read no further. */
export const TooLarge = () => <Shown path="scratch/run.log" />;

/** A file of a folder that is no task's. */
export const NoTask = () => (
  <Shown path="notes.md" over={{ project: null, below: "reading", path: "reading", task: null }} />
);

/** An address of no file. */
export const Missing = () => <Shown path="nothing.md" />;
