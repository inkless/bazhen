// Whether a script was run directly rather than imported: `import.meta.main`, which every Node
// that `engines` allows sets.

export function isMain(meta: { main: boolean }): boolean {
  return meta.main;
}
