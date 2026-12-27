import type { ReactNode } from "react";
import "./page-head.css";

export type PageHeadProps = {
  title: string;
  /** The heading's, which names the page. */
  id?: string;
  /** The way back, before the title. */
  back?: ReactNode;
  /** After the title: what is said of the page, and what is chosen or done on it. */
  children?: ReactNode;
};

/** The head of a page: its title on a line that stays while the page scrolls under it. */
export const PageHead = ({ title, id, back, children }: PageHeadProps) => (
  <header className="bz-page-head">
    {back}
    <h1 id={id}>{title}</h1>
    {children}
  </header>
);
