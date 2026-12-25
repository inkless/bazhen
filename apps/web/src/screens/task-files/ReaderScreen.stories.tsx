import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { NOW, ago } from "../fleet/fleet.fixture.ts";
import { readTask, taskBody } from "../tasks/tasks.fixture.ts";
import { ReaderScreen } from "./ReaderScreen.tsx";
import { PAGE, PICTURE, PLAN, fileAt, holding } from "./task-files.fixture.ts";

export default { title: "Task's file", component: ReaderScreen } satisfies StoryMeta;

const TASK = taskBody(
  readTask({ card: { shortId: "LK-214", title: "Keep the cart when a payment fails" } }),
);
const FILES = [
  fileAt("plan.md", { modifiedAt: ago(240) }),
  fileAt("notes.md", { bytes: 6_540 }),
  fileAt("handoff.md", { bytes: 3_080 }),
  fileAt("files/compare.html", { bytes: 812 }),
  fileAt("files/shots.html", { bytes: 1_204 }),
  fileAt("shots.md", { bytes: 402 }),
  fileAt("files/before.png", { bytes: PICTURE.size, modifiedAt: ago(7200) }),
  fileAt("files/after.png", { bytes: 40 }),
  fileAt("files/before-and-after-the-second-try/a-comparison-of-three-carts.md", { bytes: 90 }),
  fileAt("scratch/cart.db", { bytes: 12_288 }),
  fileAt("scratch/run.log", { bytes: 1_468_006, modifiedAt: ago(10_800) }),
  fileAt("scratch/totals.csv", { bytes: 96 }),
];
const TEXTS = {
  "plan.md": PLAN,
  "files/shots.html": `<style>body { font: 16px/1.5 system-ui; margin: 24px } img { max-width: 100% }</style>
<h1>The cart, before</h1><p>As the page is now.</p><img src="before.png" alt="An empty cart">
<h2>After</h2><img src="after.png" alt="The cart as it was"><p>That one was cut short.</p>`,
  "shots.md":
    "# The cart, before and after\n\nAs the page is now:\n\n![An empty cart](files/before.png)\n\n" +
    "And as it will be:\n\n![The cart as it was](files/after.png)\n\nThat one was cut short.\n",
  "files/before.png": PICTURE,
  "files/after.png": PICTURE.slice(0, 40),
  "scratch/cart.db": "SQLite format 3\0",
  "files/compare.html": PAGE,
  "files/before-and-after-the-second-try/a-comparison-of-three-carts.md":
    "# Three carts\n\nThe second keeps what was in it.\n",
  "scratch/totals.csv": "payment,before,after\nsettled,0,0\nrefused,0,3\n",
};

const Shown = ({ path, more = false }: { path: string; more?: boolean }) => (
  <FakeApp answer={holding(FILES, TEXTS, more)} serve={() => ({ body: TASK })}>
    <div style={{ display: "flex", flexDirection: "column", height: "90vh" }}>
      <ReaderScreen id="LK-214" path={path} now={NOW} />
    </div>
  </FakeApp>
);

/** A page of Markdown, with a part of each kind that is drawn. */
export const Markdown = () => <Shown path="plan.md" />;

/** A page of HTML, in a frame that runs and loads nothing. */
export const Html = () => <Shown path="files/compare.html" />;

/** Markdown with a picture beside it, and one that is damaged. */
export const MarkdownPictures = () => <Shown path="shots.md" />;

/** HTML with a picture beside it written in, and one that is damaged left out. */
export const HtmlPictures = () => <Shown path="files/shots.html" />;

/** A name too long for a narrow room, where it is cut. */
export const LongName = () => (
  <Shown path="files/before-and-after-the-second-try/a-comparison-of-three-carts.md" />
);

/** Any other text, as it is; the list may not be whole. */
export const Text = () => <Shown path="scratch/totals.csv" more />;

/** A picture, which stands still here, as less motion is asked for. */
export const Picture = () => <Shown path="files/before.png" />;

/** A picture that ends before anything of it can be drawn. */
export const BrokenPicture = () => <Shown path="files/after.png" />;

/** One that is neither text nor a picture. */
export const Neither = () => <Shown path="scratch/cart.db" />;

/** One larger than is read of a text, which is read no further. */
export const TooLarge = () => <Shown path="scratch/run.log" />;

/** An address of no file the list names. */
export const Missing = () => <Shown path="../../secret.txt" />;
