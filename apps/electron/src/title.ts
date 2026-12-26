/** How many things need the person, as the page says at the start of its title: `(2) Bazhen`. */
export const countIn = (title: string): number => Number(/^\((\d+)\) /.exec(title)?.[1] ?? 0);
