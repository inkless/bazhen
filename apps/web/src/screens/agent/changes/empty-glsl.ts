/**
 * A grammar of GLSL that colours nothing. C++'s asks for one, for shaders within its strings, and
 * Shiki refuses C++ without it, but nobody gives a licence for the one Shiki has. The build puts this
 * in its place (`vite.config.ts`).
 */
export default [{ name: "glsl", scopeName: "source.glsl", patterns: [] }];
