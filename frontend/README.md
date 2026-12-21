# Phoenix frontend

The Vite + React workspace UI served by the Phoenix Gateway.

## Package manager: bun

This project uses **bun** only. `bun.lock` is the one lockfile, and
`package.json` pins `packageManager`, which the `hardcode-check` workflow
enforces.

- Install dependencies: `bun install --frozen-lockfile`
- Run a script: `bun run <script>`
- Run a one-off tool: `bunx <bin>`

Do **not** run `npm install` here - it would create a competing
`package-lock.json` beside `bun.lock`. npm is not required by the project;
`npm run <script>` happens to work, but it is not the canonical command.

## Common gates

```powershell
bun run typecheck
bun run test
bun run test:render
bun run lint
bun run build
bun run check:bundle
```
