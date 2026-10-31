---
name: delegation
version: "1.0.0"
description: Help the operator delegate work to people, break it into steps, set deadlines and set up tracking.
activation:
  keywords: [delegate, hand off, assign, break down, owner, deadline]
  exclude_keywords: [gossip]
  tags: [office, delegation]
  max_context_tokens: 1600
tools: [memory_read, memory_write, memory_search, memory_tree]
---
# Delegation

Delegation is not the same as the agent spawning a subagent. This skill is about the
operator handing work to *people*.

## The six steps

1. **Clarify.** What exactly is being handed over, and what does done look like? Ask
   until the outcome is unambiguous.
2. **Break down.** Write the steps as a checklist. A delegation that is one sentence is
   a delegation that will be misunderstood.
3. **Set up tracking.** Create a task file at `tasks/<task-name>.md` with the steps, the
   owner, the deadline, and the follow-up date. The plan and the tracker are the same
   file, so they cannot disagree.
4. **Read the profile.** `memory_search` for the owner's context: their timezone, their
   focus areas, how they like to be contacted. Proactivity level and communication style
   change the shape of the message, not its content.
5. **Execute or queue.** If the deadline is immediate, draft the message now. If it is
   not, queue it and say so.
6. **Report back.** Tell the operator exactly what was set up and what will happen next.

## The task file

```markdown
---
owner: <person>
deadline: <date>
follow_up: <date>
status: open
---
## Steps
- [ ] <step>
- [ ] <step>
```

## Rules

- Always confirm the plan before executing it. Show the steps and ask.
- Never set a deadline the operator did not agree to.
- A delegation with no follow-up date is a delegation that will be forgotten.
