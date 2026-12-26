/**
 * The languages code is coloured in, by the names Shiki has for them. The build gives the library
 * that draws the changes this list in place of Shiki's own (`vite.config.ts`), whose some 300
 * grammars would all be built in. A language is loaded once a file in it is shown.
 */
export const bundledLanguages = {
  c: () => import("@shikijs/langs/c"),
  cpp: () => import("@shikijs/langs/cpp"),
  csharp: () => import("@shikijs/langs/csharp"),
  css: () => import("@shikijs/langs/css"),
  docker: () => import("@shikijs/langs/docker"),
  fish: () => import("@shikijs/langs/fish"),
  go: () => import("@shikijs/langs/go"),
  graphql: () => import("@shikijs/langs/graphql"),
  html: () => import("@shikijs/langs/html"),
  ini: () => import("@shikijs/langs/ini"),
  java: () => import("@shikijs/langs/java"),
  javascript: () => import("@shikijs/langs/javascript"),
  json: () => import("@shikijs/langs/json"),
  jsonc: () => import("@shikijs/langs/jsonc"),
  jsx: () => import("@shikijs/langs/jsx"),
  kotlin: () => import("@shikijs/langs/kotlin"),
  lua: () => import("@shikijs/langs/lua"),
  make: () => import("@shikijs/langs/make"),
  markdown: () => import("@shikijs/langs/markdown"),
  nix: () => import("@shikijs/langs/nix"),
  php: () => import("@shikijs/langs/php"),
  proto: () => import("@shikijs/langs/proto"),
  python: () => import("@shikijs/langs/python"),
  ruby: () => import("@shikijs/langs/ruby"),
  rust: () => import("@shikijs/langs/rust"),
  scss: () => import("@shikijs/langs/scss"),
  shellscript: () => import("@shikijs/langs/shellscript"),
  sql: () => import("@shikijs/langs/sql"),
  svelte: () => import("@shikijs/langs/svelte"),
  swift: () => import("@shikijs/langs/swift"),
  terraform: () => import("@shikijs/langs/terraform"),
  toml: () => import("@shikijs/langs/toml"),
  tsx: () => import("@shikijs/langs/tsx"),
  typescript: () => import("@shikijs/langs/typescript"),
  vue: () => import("@shikijs/langs/vue"),
  xml: () => import("@shikijs/langs/xml"),
  yaml: () => import("@shikijs/langs/yaml"),
} as const;

export type CodeLanguage = keyof typeof bundledLanguages;

/** The ends of file names, after the last dot, that aren't their language's own name. */
const ENDINGS: Readonly<Record<string, CodeLanguage>> = {
  bash: "shellscript",
  cc: "cpp",
  cjs: "javascript",
  conf: "ini",
  cs: "csharp",
  cts: "typescript",
  cxx: "cpp",
  gql: "graphql",
  h: "c",
  hcl: "terraform",
  hpp: "cpp",
  htm: "html",
  js: "javascript",
  kt: "kotlin",
  kts: "kotlin",
  md: "markdown",
  mjs: "javascript",
  mk: "make",
  mts: "typescript",
  py: "python",
  pyi: "python",
  rb: "ruby",
  rs: "rust",
  sh: "shellscript",
  svg: "xml",
  tf: "terraform",
  tfvars: "terraform",
  ts: "typescript",
  yml: "yaml",
  zsh: "shellscript",
};

/** Files named whole, in lower case. */
const NAMES: Readonly<Record<string, CodeLanguage>> = {
  ".bashrc": "shellscript",
  ".zshrc": "shellscript",
  "cargo.lock": "toml",
  containerfile: "docker",
  dockerfile: "docker",
  gemfile: "ruby",
  gnumakefile: "make",
  makefile: "make",
  rakefile: "ruby",
  "tsconfig.json": "jsonc",
  "uv.lock": "toml",
};

const isLanguage = (name: string): name is CodeLanguage => Object.hasOwn(bundledLanguages, name);
const own = (of: Readonly<Record<string, CodeLanguage>>, name: string) =>
  Object.hasOwn(of, name) ? of[name] : undefined;

/** The language of the file at `path`, as its name tells; plain "text" for one not listed here. */
export function languageOf(path: string): CodeLanguage | "text" {
  const name = path.slice(path.lastIndexOf("/") + 1).toLowerCase();
  const ending = name.slice(name.lastIndexOf(".") + 1);
  const known = own(NAMES, name) ?? own(ENDINGS, ending);
  if (known !== undefined) return known;
  return name.includes(".") && isLanguage(ending) ? ending : "text";
}
