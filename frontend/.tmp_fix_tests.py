import re

# agent-status: add name:"" to expected LiveSubagent literals
p = "tests/unit/agent-status.test.mjs"
s = open(p, encoding="utf-8").read()
s = s.replace('      id: "sub-1",\n      role: "researcher",', '      id: "sub-1",\n      name: "",\n      role: "researcher",')
s = s.replace('      id: "sub-2",\n      role:', '      id: "sub-2",\n      name: "",\n      role:')
open(p, "w", encoding="utf-8").write(s)
print("agent-status name fields:", s.count('name: ""'))

# comm reaction payload
p = "tests/unit/comm-group-roster.test.mjs"
s = open(p, encoding="utf-8").read()
s = s.replace('{ actor: "user", emoji: "👍" }', '{ reaction: "👍", bot_name: "user" }')
s = s.replace('{ actor: "user", emoji: "thumbsup" }', '{ reaction: "thumbsup", bot_name: "user" }')
s = s.replace('target_room: "test-board"', 'to_group: "test-board"')
open(p, "w", encoding="utf-8").write(s)
print("comm to_group:", s.count('to_group'))

# kill-switch usage stub: /usage/dashboard
p = "tests/unit/kill-switch-usage-honesty.test.mjs"
s = open(p, encoding="utf-8").read()
s = s.replace('/console/usage', '/usage/dashboard')
open(p, "w", encoding="utf-8").write(s)
print("kill-switch usage/dashboard:", s.count('/usage/dashboard'))

# package.json bun -> pnpm/tsc
p = "package.json"
s = open(p, encoding="utf-8").read()
s = s.replace('"typecheck": "bunx tsc --noEmit"', '"typecheck": "tsc --noEmit"')
s = s.replace('"lint": "bun run typecheck"', '"lint": "pnpm typecheck"')
open(p, "w", encoding="utf-8").write(s)
print("package.json fixed:", '"typecheck": "tsc --noEmit"' in s)
