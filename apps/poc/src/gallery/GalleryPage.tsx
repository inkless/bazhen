import { ToggleButton } from "@bazhen/web-ui/ToggleButton.tsx";
import type { Scheme } from "@bazhen/web-ui/token-sheet.ts";
import { Failed, StoryCanvas } from "./Frame.tsx";
import { frameUrl, indexUrl, type Input, type Story } from "./gallery.ts";

const SCHEMES: readonly Scheme[] = ["light", "dark"];

/** The stories in their titles' order, each title once. */
function byTitle(stories: readonly Story[]): [string, Story[]][] {
  const groups = new Map<string, Story[]>();
  for (const story of stories) groups.set(story.title, [...(groups.get(story.title) ?? []), story]);
  return [...groups];
}

/**
 * The sidebar of stories, and the chosen one in a light pane and a dark one side by side. Each
 * pane is a `color-scheme` of its own, which every token that differs by scheme resolves by: the
 * dev server refuses to be framed, so a pane can't be an iframe. An overlay a story opens is
 * portalled to the page's body and drawn in the page's scheme, so each pane links to its story
 * alone, where the page's scheme is the pane's.
 */
export function GalleryPage({
  stories,
  chosen,
  input,
  coarse,
}: {
  stories: readonly Story[];
  chosen: string | undefined;
  input: Input;
  /** The tokens a coarse pointer sets, set on each pane under coarse input. */
  coarse: readonly (readonly [string, string])[];
}) {
  const story = chosen === undefined ? stories[0] : stories.find((s) => s.id === chosen);
  return (
    <div className="gallery">
      <nav aria-label="Stories" className="gallery-sidebar">
        <ToggleButton
          isSelected={input === "coarse"}
          onChange={(on) => {
            if (story !== undefined) location.search = indexUrl(story.id, on ? "coarse" : "fine");
          }}
        >
          Coarse input
        </ToggleButton>
        {byTitle(stories).map(([title, group]) => (
          <section key={title}>
            <h2 className="gallery-title">{title}</h2>
            <ul className="gallery-list">
              {group.map((s) => (
                <li key={s.id}>
                  <a href={indexUrl(s.id, input)} aria-current={s === story ? "page" : undefined}>
                    {s.name}
                  </a>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </nav>
      <main className="gallery-panes">
        {story === undefined ? (
          <Failed>{chosen === undefined ? "There are no stories." : `No story ${chosen}.`}</Failed>
        ) : (
          SCHEMES.map((scheme) => (
            <section
              key={`${story.id} ${scheme} ${input}`}
              aria-label={`${story.title}, ${story.name}, ${scheme}`}
              className="gallery-pane"
              style={{ colorScheme: scheme }}
              ref={(pane) => {
                if (input !== "coarse") return;
                for (const [property, value] of coarse) pane?.style.setProperty(property, value);
              }}
            >
              <a href={frameUrl(story.id, scheme, input)} className="gallery-alone">
                Open alone
              </a>
              <StoryCanvas story={story} scheme={scheme} />
            </section>
          ))
        )}
      </main>
    </div>
  );
}
