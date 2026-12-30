import path from "node:path";
import { fileURLToPath } from "node:url";

export function runGeneratorCli({ scriptUrl, defaultRoot, generate, errorLabel, formatSuccess, argv = process.argv }) {
  if (!argv[1] || path.resolve(argv[1]) !== fileURLToPath(scriptUrl)) return false;

  const args = argv.slice(2);
  const check = args.includes("--check");
  const positional = args.find((arg) => !arg.startsWith("--"));
  const root = positional ? path.resolve(positional) : defaultRoot;
  try {
    const result = generate(root, { check });
    if (check && result.drift.length) {
      for (const line of result.drift) console.error(`  [DRIFT] ${line}`);
      process.exit(1);
    }
    console.log(formatSuccess({ check, root, result }));
  } catch (error) {
    console.error(`${errorLabel}: ${error.message}`);
    process.exit(1);
  }
  return true;
}
