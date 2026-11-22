---
name: office-bootstrap
version: "1.0.0"
description: Create the office workspace layout, seed it with the current state, and report what was found.
activation:
  keywords: [bootstrap, set up, office, initialise, initialize, scaffold]
  exclude_keywords: [gossip]
  tags: [office, setup]
  max_context_tokens: 1300
tools: [memory_read, memory_write, memory_search, memory_tree, fs_read, fs_list_dir, apply_patch]
---
# Office bootstrap

Create the office layout in the workspace, once. The layout is a convention over
directories, so creating it is a handful of empty directories and a calibration file.

## What to create

```text
projects/commitments/open/
projects/commitments/resolved/
projects/commitments/signals/pending/
projects/commitments/signals/expired/
projects/commitments/parked-ideas/
projects/commitments/decisions/
projects/commitments/tech-debt/
projects/commitments/calibration.md
context/intel/
tasks/
```

## Calibration file

`projects/commitments/calibration.md` starts with:

```markdown
# Calibration

Dismissed false positives, so they are not reported again.

| Pattern | Dismissed on | Reason |
|---|---|---|
```

It grows as reviews dismiss things. A review that repeats a dismissed finding is a
review nobody read, and this file is the evidence that it happened.

## Before creating

Check what is already there. The layout may be partially present, and re-creating a
directory that holds records is at best pointless and at worst destructive. Read the
directory first.

## What to report

- The directories that were created
- The directories that already existed
- The records found in each of them, by kind and count
- Any record that could not be parsed, named explicitly

A record that cannot be parsed is a record no routine can find. Name it rather than
skipping it, because a silently-skipped commitment is the exact failure this whole
system exists to prevent.

## What not to do

- Do not create commitments. Bootstrap is structure, not content.
- Do not move existing records into the layout. The operator's files are the operator's
  files until they ask otherwise.
- Do not run this twice in a row without being asked.
