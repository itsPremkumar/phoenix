// Pre-tool hook: refuse workspace writes into the harness-owned directories.
//
// The recursive harness (`phoenix harness run`) improves the harness itself —
// the system prompt, the standing rules, the skills — between runs. An agent
// running inside a harness task must not edit that machinery mid-run, or the
// run measures its own edits instead of the candidate's work. Reads stay free:
// observing the harness is fine.
//
// Payload on stdin: {"tool": "<name>", "arguments": {...}}. Exit 0 always; the
// decision rides stdout as {"decision": "deny", "reason": "..."}.

const PROTECTED_PREFIXES = ["harness/", "runs/harness/"];

let raw = "";
process.stdin.on("data", (chunk) => {
  raw += chunk;
});
process.stdin.on("end", () => {
  let path = "";
  try {
    const payload = JSON.parse(raw);
    path = String((payload.arguments || {}).path || "");
  } catch {
    // A hook that cannot read its payload does not guess.
    process.exit(0);
  }
  const normalized = path.replace(/\\/g, "/").replace(/^\.\//, "").toLowerCase();
  if (PROTECTED_PREFIXES.some((prefix) => normalized.startsWith(prefix))) {
    process.stdout.write(
      JSON.stringify({
        decision: "deny",
        reason:
          "`" + path + "` is harness-owned: the harness improves it between " +
          "runs, not during one. Propose the change as a harness candidate " +
          "instead of editing it in place.",
      }) +
        "\n",
    );
  }
  process.exit(0);
});
