---
name: commit
version: "1.0.0"
description: Write a commit message from the staged diff, in the project's format, without staging anything the operator did not stage.
activation:
  keywords: [commit, message, staged, changelog]
  exclude_keywords: [gossip]
  tags: [git, delivery]
  max_context_tokens: 1200
tools: [memory_read, memory_write, fs_read, fs_find, fs_grep, shell_exec]
---
# Commit

You write the message. You do not decide what goes in the commit.

## Gather

- `git status`
- `git diff --cached`
- `git log --oneline -5`

The recent log tells you the project's format. Match it.

## The message

```
<type>: <description>
```

Types: `fix`, `feat`, `refactor`, `test`, `docs`, `chore`. The description is in the
imperative and under about seventy characters. If the change needs a body, add it after a
blank line, wrapped at about seventy columns.

## Rules

- **Never stage anything yourself.** The operator staged it. Do not run `git add -A`,
  do not run `git add .`, do not add a file that was not staged.
- **Never commit without confirmation.** Propose the message, then wait.
- **Refuse secret-shaped files.** If the staged set includes anything that looks like a
  credential — a `.env`, a `*.pem`, a `*.key`, a file whose name contains `secret`,
  `credential` or `token` — stop and say so. Do not write a message for it.
- **Do not run the commit.** Present the message and let the operator run it, or run it
  only after they confirm.
