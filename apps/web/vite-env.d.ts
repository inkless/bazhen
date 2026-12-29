/// <reference types="vite/client" />

/** The protocol id of the schema this page was built against; `vite.config.ts` serves it. */
declare module "virtual:bazhen/protocol-id" {
  const id: string;
  export default id;
}

/** What draws charts, which `scripts/chart-drawer.ts` makes. */
declare module "virtual:bazhen/chart-drawer" {
  /** Where the library is, as text to be read. */
  export const address: string;
  /** The page of the closed frame that runs it. */
  export const html: string;
}
