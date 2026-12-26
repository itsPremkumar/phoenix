import { execFileSync } from "node:child_process";

/** Return repository paths in the Git index, including staged additions. */
export function listTrackedFiles(root) {
  const output = execFileSync("git", ["ls-files", "-z"], {
    cwd: root,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
  return new Set(output.split("\0").filter(Boolean));
}
