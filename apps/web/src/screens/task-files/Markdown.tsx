import { Icon } from "@bazhen/web-ui/Icon.tsx";
import type { MarkedToken, Token, Tokens } from "marked";
import { Fragment, type ReactNode, createElement, memo, use } from "react";
import { DestinationContext } from "../../shell/addresses.ts";
import { RouteLink } from "../../shell/router.tsx";
import type { Route } from "../../shell/routes.ts";
import { unescaped } from "../../subjects/task-files.ts";
import { Chart } from "./charts/Chart.tsx";
import { LONGEST_LINK, pathFrom } from "./files.ts";
import { type Page, withCharacters, wordsOf } from "./page.ts";
import { Drawn } from "./Picture.tsx";
import { type InPage, PicturesContext } from "./pictures.ts";
import "./markdown.css";

/** How far lists and quotes are drawn within each other; what is deeper is shown as it is written. */
const DEEPEST = 24;

export type MarkdownProps = {
  page: Page;
  /** The file's path, which its links to other files start from. */
  path: string;
  /** The id of the element of the heading that `slug` names. */
  idOf: (slug: string) => string;
  /** The route of the file at such a path, if there is one. */
  routeTo: (path: string) => Route | undefined;
  /** Goes to a heading of this page. */
  onHeading: (slug: string) => void;
  /** The level of the heading the page stands under, 1 where its file's name heads it. */
  under?: number;
  /** Draws words of the page, where they are to be more than words. */
  textAs?: (text: string) => ReactNode;
};

type Parts = MarkdownProps & {
  /** Whether it stands in a link, where another can't. */
  readonly isWithinLink?: boolean;
};

type Drawing = Parts & { readonly depth: number };

/**
 * A page of Markdown, drawn as elements of the app's own and never from HTML: what is written as
 * HTML shows as it is written. A picture shows once `PicturesContext` has it, and no other is
 * loaded. A block of mermaid's text is a chart where `ChartsContext` draws them. A link leads to a page of the app, an http(s) address, a file or a heading of the page, or is
 * only words.
 */
export const Markdown = memo((props: MarkdownProps) => (
  <div className="md">{props.page.blocks.map((token, i) => draw(token, i, props, 0))}</div>
));

/** Each kind of part this draws; any other the lexer may give one day shows as it is written. */
const KINDS: ReadonlySet<string> = new Set<MarkedToken["type"]>([
  "blockquote",
  "br",
  "checkbox",
  "code",
  "codespan",
  "def",
  "del",
  "em",
  "escape",
  "heading",
  "hr",
  "html",
  "image",
  "link",
  "list",
  "list_item",
  "paragraph",
  "space",
  "strong",
  "table",
  "text",
]);
const isKnown = (token: Token): token is MarkedToken => KINDS.has(token.type);

/** What is within `tokens`, or as it is written once that is too deep. */
const within = (tokens: readonly Token[], props: Parts, depth: number): ReactNode =>
  depth >= DEEPEST
    ? tokens.map(({ raw }) => raw).join("")
    : tokens.map((token, i) => draw(token, i, props, depth + 1));

const asWritten = (text: string): ReactNode => text;

function draw(token: Token, key: number, props: Parts, depth: number): ReactNode {
  if (!isKnown(token)) return token.raw;
  const inner = (tokens: readonly Token[]) => within(tokens, props, depth);
  const { textAs = asWritten } = props;
  switch (token.type) {
    case "space":
    case "def":
      return null;
    case "heading":
      return <Heading key={key} token={token} {...props} depth={depth} />;
    case "paragraph":
      return <p key={key}>{inner(token.tokens)}</p>;
    case "blockquote":
      return <blockquote key={key}>{inner(token.tokens)}</blockquote>;
    case "list":
      return <List key={key} token={token} {...props} depth={depth} />;
    case "list_item":
      return <li key={key}>{inner(token.tokens)}</li>;
    case "checkbox":
      return <Box key={key} isDone={token.checked} />;
    case "table":
      return <Table key={key} token={token} {...props} depth={depth} />;
    case "code": {
      const number = props.page.charts.get(token);
      if (number !== undefined) return <Chart key={key} text={token.text} number={number} />;
      return (
        <pre key={key} className="md-block">
          {textAs(token.text)}
        </pre>
      );
    }
    case "hr":
      return <hr key={key} />;
    case "html":
      return token.block ? (
        <pre key={key} className="md-written">
          {textAs(token.raw.trimEnd())}
        </pre>
      ) : (
        <Fragment key={key}>{textAs(token.raw)}</Fragment>
      );
    case "text":
      return token.tokens === undefined ? (
        <Fragment key={key}>{textAs(withCharacters(token.text))}</Fragment>
      ) : (
        inner(token.tokens)
      );
    case "escape":
      return token.text;
    case "strong":
      return <strong key={key}>{inner(token.tokens)}</strong>;
    case "em":
      return <em key={key}>{inner(token.tokens)}</em>;
    case "del":
      return <del key={key}>{inner(token.tokens)}</del>;
    case "codespan":
      return <code key={key}>{textAs(token.text)}</code>;
    case "br":
      return <br key={key} />;
    case "image":
      return <Picture key={key} token={token} {...props} depth={depth} />;
    case "link":
    default:
      return <Link key={key} token={token} {...props} depth={depth} />;
  }
}

/** A heading, as far under the one the page stands under as it is written under none. */
function Heading({ token, ...props }: Drawing & { token: Tokens.Heading }) {
  const { page, idOf, depth, under = 1 } = props;
  const heading = page.headings.get(token);
  return createElement(
    `h${Math.min(token.depth + under, 6)}`,
    {
      "data-level": token.depth,
      ...(heading === undefined ? {} : { id: idOf(heading.slug), tabIndex: -1 }),
    },
    within(token.tokens, props, depth),
  );
}

function List({ token, ...props }: Drawing & { token: Tokens.List }) {
  const items = token.items.map((item, i) => (
    <li key={i} data-task={item.task || undefined}>
      {within(item.tokens, props, props.depth)}
    </li>
  ));
  if (!token.ordered) return <ul>{items}</ul>;
  return <ol start={token.start === "" ? undefined : token.start}>{items}</ol>;
}

/** A step's box, which only shows how it stands: the file is the agents' to write. */
const Box = ({ isDone }: { isDone: boolean }) => (
  <span className="md-box" data-done={isDone || undefined}>
    {isDone ? <Icon name="check" size="sm" /> : null}
    <span className="visually-hidden">{isDone ? "Done: " : "To do: "}</span>
  </span>
);

/** A table, which scrolls by itself where it is wider than the page. */
function Table({ token, ...props }: Drawing & { token: Tokens.Table }) {
  const cells = (row: readonly Tokens.TableCell[], Cell: "td" | "th") =>
    row.map((cell, i) => (
      <Cell key={i} data-align={cell.align ?? undefined}>
        {within(cell.tokens, props, props.depth)}
      </Cell>
    ));
  return (
    <div className="md-table" role="region" aria-label="Table" tabIndex={0}>
      <table>
        <thead>
          <tr>{cells(token.header, "th")}</tr>
        </thead>
        <tbody>
          {token.rows.map((row, i) => (
            <tr key={i}>{cells(row, "td")}</tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** The route of the file that `href` leads to, if it leads to one. */
function routeOf(href: string, { path, routeTo }: MarkdownProps): Route | undefined {
  const to = href.length > LONGEST_LINK ? undefined : pathFrom(path, withCharacters(href));
  return to === undefined ? undefined : routeTo(to);
}

/** Why a picture that is a file isn't shown, after its words. */
const WHY: Readonly<Record<Exclude<InPage["is"], "shown">, string>> = {
  "too-large": " (too large to show here)",
  damaged: " (damaged)",
  "not-picture": " (not a picture that can be shown)",
  unread: " (can't be read)",
  elsewhere: " (in another folder)",
};

/** A picture of the same folder, or what it shows in words, which lead to it and say why. */
function Picture({ token, ...props }: Drawing & { token: Tokens.Image }) {
  const pictures = use(PicturesContext);
  const { tokens, text, href } = token;
  const shows = wordsOf(tokens) || withCharacters(text) || href.slice(0, LONGEST_LINK);
  const to = href.length > LONGEST_LINK ? undefined : pathFrom(props.path, withCharacters(href));
  const route = to === undefined ? undefined : props.routeTo(to);
  if (to === undefined || route === undefined) {
    return <span className="md-picture">{`Picture: ${shows}`}</span>;
  }
  const picture = pictures.get(to);
  if (picture === undefined) {
    return <span className="md-picture md-picture-coming">{`Picture: ${shows}`}</span>;
  }
  if (picture.is === "shown")
    return <Drawn opened={picture} type={picture.blob.type} name={shows} />;
  return (
    <span className="md-picture">
      {"Picture: "}
      {props.isWithinLink ? (
        shows
      ) : (
        <RouteLink to={route} going="into">
          {shows}
        </RouteLink>
      )}
      {WHY[picture.is]}
    </span>
  );
}

function Link({ token, ...props }: Drawing & { token: Tokens.Link }) {
  const destinationOf = use(DestinationContext);
  const { page, onHeading, depth } = props;
  const words = within(token.tokens, { ...props, isWithinLink: true }, depth);
  if (token.href.length > LONGEST_LINK) return words;
  const href = withCharacters(token.href);
  const to = destinationOf(href);
  if (to !== null) {
    if ("route" in to)
      return (
        <RouteLink to={to.route} going="into">
          {words}
        </RouteLink>
      );
    return (
      <a href={to.outside} target="_blank" rel="noopener noreferrer">
        {words}
      </a>
    );
  }
  if (href.startsWith("#")) {
    const slug = unescaped(href.slice(1)).toLowerCase();
    if (!page.slugs.has(slug)) return words;
    return (
      <button type="button" className="md-link" onClick={() => onHeading(slug)}>
        {words}
      </button>
    );
  }
  const route = routeOf(token.href, props);
  return route === undefined ? (
    words
  ) : (
    <RouteLink to={route} going="into">
      {words}
    </RouteLink>
  );
}
