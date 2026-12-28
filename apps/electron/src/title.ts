/** No more are counted: a title may be another computer's, which can say what it likes. */
const MOST = 999;

/** How many things need the person, as the page says at the start of its title: `(2) Bazhen`. */
export const countIn = (title: string): number =>
  Math.min(Number(/^\((\d+)\) /.exec(title)?.[1] ?? 0), MOST);

/** The title of a computer called `name` here with `count` such things, as its page would say it. */
export const titleOf = (name: string, count: number): string =>
  `${count > 0 ? `(${count}) ` : ""}${name} · Bazhen`;
