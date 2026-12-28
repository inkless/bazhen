/** No more are counted: a title may be another computer's, which can say what it likes. */
const MOST = 999;

/** How many things need the person, as the page says at the start of its title: `(2) Bazhen`. */
export const countIn = (title: string): number =>
  Math.min(Number(/^\((\d+)\) /.exec(title)?.[1] ?? 0), MOST);
