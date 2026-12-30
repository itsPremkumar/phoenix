/** Blank block and line comments while preserving the source's line numbers. */
export function blankSourceComments(source) {
  return source
    .replace(/\/\*[\s\S]*?\*\//g, (match) => match.replace(/[^\n]/g, " "))
    .split("\n")
    .map((line) => {
      const commentStart = line.indexOf("//");
      return commentStart === -1 ? line : line.slice(0, commentStart);
    })
    .join("\n");
}

/** Remove JavaScript, TypeScript, and JSX comments from a source snippet. */
export function stripSourceComments(source) {
  return source
    .replace(/\{\/\*[\s\S]*?\*\/\}/g, "")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/^\s*\/\/.*$/gm, "");
}
