import { Button } from "@bazhen/web-ui/Button.tsx";
import { SearchField } from "@bazhen/web-ui/SearchField.tsx";
import type { ThemeStore } from "@bazhen/web-ui/theme.ts";
import { ThemeSwitch } from "@bazhen/web-ui/ThemeSwitch.tsx";
import { ToggleButton } from "@bazhen/web-ui/ToggleButton.tsx";
import type { Scheme } from "@bazhen/web-ui/token-sheet.ts";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { Failed, StoryCanvas } from "./Frame.tsx";
import {
  applyInput,
  chosenBy,
  filterGroups,
  frameUrl,
  groupsOf,
  withInput,
  type Chosen,
  type Group,
  type Input,
  type PageQuery,
  type Story,
} from "./gallery.ts";

function onHash(listener: () => void) {
  window.addEventListener("hashchange", listener);
  return () => window.removeEventListener("hashchange", listener);
}

/**
 * The index: a sidebar of every story, and the stories of the group the hash names, in the page's
 * own scheme. Each scrolls on its own.
 */
export function GalleryPage({
  stories,
  initialInput,
  coarse,
  theme,
  query,
}: {
  stories: readonly Story[];
  initialInput: Input;
  /** The tokens a coarse pointer sets, set on the page under coarse input. */
  coarse: readonly (readonly [string, string])[];
  theme: ThemeStore;
  query: PageQuery;
}) {
  const [groups] = useState(() => groupsOf(stories));
  const [input, setInput] = useState(initialInput);
  const hash = useSyncExternalStore(onHash, () => location.hash);
  const scheme = useSyncExternalStore(theme.subscribe, theme.scheme);
  const chosen = chosenBy(hash, groups);
  const content = useRef<HTMLElement>(null);

  // The browser follows a hash before the group it names is drawn.
  useLayoutEffect(() => {
    const story = document.getElementById(hash.replace(/^#/, ""));
    if (story !== null) story.scrollIntoView();
    else content.current?.scrollTo(0, 0);
  }, [hash]);

  return (
    <div className="gallery">
      <nav aria-label="Stories" className="gallery-sidebar">
        <div className="gallery-controls">
          <ThemeSwitch store={theme} />
          <ToggleButton
            isSelected={input === "coarse"}
            onChange={(on) => {
              const next = on ? "coarse" : "fine";
              applyInput(next, coarse, document.documentElement.style);
              query.replace(withInput(query.read(), next));
              setInput(next);
            }}
          >
            Coarse input
          </ToggleButton>
        </div>
        <Index groups={groups} chosen={chosen} />
      </nav>
      <main ref={content} className="gallery-content" tabIndex={0}>
        {chosen === undefined ? (
          <Failed>
            {groups.length === 0 ? "There are no stories." : `Nothing is at ${hash}.`}
          </Failed>
        ) : (
          <>
            <h1 id={chosen.group.id} className="gallery-heading">
              {chosen.group.title}
            </h1>
            {chosen.group.stories.map((story) => (
              <StoryCard key={story.id} story={story} scheme={scheme} input={input} />
            ))}
          </>
        )}
      </main>
    </div>
  );
}

/** A filter, and under it the groups it leaves, each a link over its stories' links. */
function Index({ groups, chosen }: { groups: readonly Group[]; chosen: Chosen | undefined }) {
  const [filter, setFilter] = useState("");
  const shown = filterGroups(groups, filter);
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
  }, []);
  return (
    <>
      <SearchField label="Filter stories" value={filter} onChange={setFilter} />
      <div ref={list} className="gallery-index">
        {shown.length === 0 && <p className="gallery-none">No story matches.</p>}
        {shown.map(({ id, title, stories }) => (
          <section key={id}>
            <h2 className="gallery-title">
              <a href={`#${id}`} aria-current={id === chosen?.group.id ? "page" : undefined}>
                {title}
              </a>
            </h2>
            <ul className="gallery-list">
              {stories.map((story) => (
                <li key={story.id}>
                  <a
                    href={`#${story.id}`}
                    aria-current={story.id === chosen?.story?.id ? "location" : undefined}
                  >
                    {story.name}
                  </a>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
    </>
  );
}

/**
 * One story under its name. One that draws an overlay open waits for its button, which draws it
 * afresh each time.
 */
function StoryCard({ story, scheme, input }: { story: Story; scheme: Scheme; input: Input }) {
  const [opened, setOpened] = useState(0);
  return (
    <section id={story.id} aria-label={`${story.title}, ${story.name}`} className="gallery-story">
      <header className="gallery-story-head">
        <h2 className="gallery-story-name">{story.name}</h2>
        {story.overlay && (
          <Button size="sm" onPress={() => setOpened((n) => n + 1)}>
            Open
          </Button>
        )}
        <a href={frameUrl(story.id, scheme, input)} className="gallery-alone">
          Open alone
        </a>
      </header>
      {(!story.overlay || opened > 0) && <StoryCanvas key={opened} story={story} scheme={scheme} />}
    </section>
  );
}
