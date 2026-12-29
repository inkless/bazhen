import { SearchField, type SearchFieldProps } from "@bazhen/web-ui/SearchField.tsx";
import { type ComponentProps, type ReactNode, useId } from "react";
import { PageHead } from "../../shell/PageHead.tsx";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import "./list-page.css";

export type ListPageProps = Omit<ComponentProps<"section">, "title"> & {
  title: string;
  /** What its sections are, as the pane they scroll in is called. */
  sections: string;
  /** The way back, before the title. */
  back?: ReactNode;
  /** Beside the title: which of it is shown. */
  choice?: ReactNode;
  /** A box at the end of the head that finds something on the page; its room alone until there is something to find. */
  search?: Pick<SearchFieldProps, "label" | "value" | "onChange"> | "later";
};

/** A page of lists: its title and choices in a head, and its sections under it. */
export function ListPage({
  title,
  sections,
  back,
  choice,
  search,
  children,
  ...rest
}: ListPageProps) {
  const id = useId();
  return (
    <section className="list-page" aria-labelledby={id} {...rest}>
      <PageHead title={title} id={id} back={back}>
        {choice}
        {search === "later" ? (
          <div className="list-page-search-room" />
        ) : (
          search && <SearchField {...search} hideLabel placeholder={search.label} />
        )}
      </PageHead>
      <ScrollPane label={sections}>
        <div className="list-page-body">{children}</div>
      </ScrollPane>
    </section>
  );
}

export type ListSectionProps = {
  /** Its heading's, which names its list too. */
  id: string;
  title: ReactNode;
  /** Beside the heading, quieter: how many there are, what they are. */
  aside?: ReactNode;
  /** The way to all of it, at the end of the heading's line. */
  more?: ReactNode;
  children: ReactNode;
};

/** A list on the page under its own heading. */
export const ListSection = ({ id, title, aside, more, children }: ListSectionProps) => (
  <section className="list-section" aria-labelledby={id}>
    <header className="list-section-head">
      <h2 id={id}>{title}</h2>
      {aside}
      {more}
    </header>
    {children}
  </section>
);
