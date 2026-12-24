---
name: worktree
description: Opens or safely removes a Crontray Git worktree. Use when asked to create, open, switch to, remove, delete, or clean up a worktree, or when invoked with $worktree [name | remove [name]].
---

# worktree

## Invocation

```text
$worktree <name>           create or open the worktree for a branch
$worktree remove [name]    remove the named or current worktree
```

Treat `remove`, `delete`, `rm`, `drop`, `cleanup`, and equivalent wording
as removal requests. With no argument, show `git worktree list` and ask
which action the user wants.

## Paths

Find the base checkout from the first entry in `git worktree list --porcelain`.
From that checkout, worktrees live in `../crontray.worktrees/<name>`, with
each `/` in the branch name replaced by `-`. For example, `feature/26-items`
uses `../crontray.worktrees/feature-26-items`.

## Open

1. Inspect `git worktree list --porcelain`. Reuse an existing checkout of
   the requested branch. If the intended path is occupied by another branch
   or a directory outside the worktree list, stop and report the collision.
2. Fetch `origin`. Use the matching local branch if it exists, track the
   matching remote branch if only that exists, or create a branch from
   `origin/main` by default.

   ```bash
   git worktree add "$path" "$name"
   git worktree add --track -b "$name" "$path" "origin/$name"
   git worktree add --no-track -b "$name" "$path" origin/main
   ```

3. Move the session into the selected worktree. If the tool cannot retain
   the working directory, use absolute paths and `git -C "$path"`. Report
   the path and branch.

Once the Cargo project exists, each worktree has its own `target/`
directory by default, so its first build is slower. Manual runs from
different worktrees may share per-user data. Check the current specification
before running the app.

## Remove

1. Find the named worktree or use the current one. If no name was given
   from the base checkout, list the worktrees and ask which one to remove.
   The base checkout is excluded from removal.
2. Check for changes with
   `git -C "$path" status --porcelain --untracked-files=all`. For a detached
   HEAD, check for commits absent from local and remote-tracking branches
   with `git -C "$path" log --oneline HEAD --not --branches --remotes`.
   Check for running processes associated with the worktree, including
   editors, other agent sessions, and the app. On Linux, inspect
   `/proc/*/cwd` and `/proc/*/exe` for paths inside the worktree.
3. If a check finds anything or cannot be completed, report it and wait for
   the user's direction. Stashing, committing, stopping processes, using
   `--force`, and deleting a branch each require an explicit yes for that
   action.
4. Move the session out of the target before running
   `git -C "$base" worktree remove "$path"`. Keep the branch unless the user
   explicitly confirms its deletion. Report the removed path, the branch
   status, and the current working directory.
