---
name: coding
version: "1.0.0"
description: Edit code the way it should be edited — read before you write, patch instead of overwrite, and verify before you finish.
activation:
  keywords: [edit, patch, refactor, implement, fix, code, write file]
  exclude_keywords: [memory, routine, schedule]
  tags: [code, editing]
  max_context_tokens: 1600
tools: [memory_read, memory_write, fs_read, fs_find, fs_grep, fs_list_dir, apply_patch, shell_exec]
---
# Coding

## The order

1. **Read first.** `fs_read` the file before you change it. A patch built from a
   remembered version of a file is a patch that applies to nothing.
2. **Find before you write.** `fs_find` and `fs_grep` to find every place the pattern
   appears. A fix that changes one of the four call sites is not a fix.
3. **Prefer `apply_patch` to `fs_write`.** A patch shows what changed. An overwrite
   hides it.
4. **Use `fs_find`, `fs_grep` and `fs_list_dir`, not the shell,** to explore. The shell
   is for running the code, not for finding it.

## The rule that matters

**Fix the pattern, not the instance.** If the same mistake appears in four places, the
fix is the shared code, and the four call sites come along for free. If you patch the
four instances, the fifth one will be wrong too.

## Verify before you finish

This is not optional. Do it in this order:

1. **Reproduce first.** Before you change anything, make the failure happen and show it.
2. **Change it.**
3. **Re-run the reproduction.** Show that it now passes.
4. **Run the sibling tests.** The ones next door, not just the one you broke.
5. **A test you broke is your bug.** Not the test's.
6. **Re-read the final diff.** With your eyes, not your memory of what you intended.

If you cannot reproduce the problem, say so and stop. A change you cannot reproduce is a
change you cannot verify.
