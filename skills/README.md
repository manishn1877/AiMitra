# Skills

A skill is a saved set of instructions. Type `/name` followed by your request. It is text only: nothing in a skill is ever run.

The folders here are the **starter skills**. The web app includes them; in the desktop app, add them with **Library → Personalise → Add starter skills**. You can also write your own there.

## Format

`<name>/SKILL.md`, where `name` uses lowercase letters, digits and dashes:

```
---
name: code-review
description: One line saying when to use it
---
The instructions.
```

Optional fields: `enabled`, `user-invocable`, `model-invocable` (each `true` or `false`).

New starter skills are welcome. Keep them under 600 characters so they work in both apps.
