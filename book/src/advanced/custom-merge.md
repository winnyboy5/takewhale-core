# Custom Merge Strategies

This page says which merge strategies exist. You need it if you want to change how merges treat conflicts.

You cannot add your own merge strategy. Takewhale has three built-in strategies:

| Strategy | What it does |
|---|---|
| `recursive` | Default. Merges what it can and stops on conflicts |
| `ours` | Keeps your current branch's version of each conflicting file |
| `theirs` | Keeps the other branch's version of each conflicting file |

Choose one with `takewhale merge -s <strategy> <branch>`.

A binary file changed on both branches is always a conflict under `recursive`.
See [Merging Media Files](../guides/merging-media.md) for how to resolve it.
