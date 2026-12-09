# The server

Names and paths are the defaults; the installer configuration can change them.

## Users

| User | Purpose |
|---|---|
| `gitcontent` | the **hosting user**: runs gitolite and owns the bare repos. Developers ssh in as this user, and gitolite decides by their key what they may do. |
| `content` | the **file owner**: owns the trees and their git dirs, and runs gitofish. It can't log in, has no ssh key and no root command. |
| `www-data`, … | the **runtime users** of your sites. They read the tree through its group. They can't read the git dirs or the bare repos. |

gitolite runs gitofish as the file owner through `sudo`. That is the only thing the hosting user
may run as `content`.

## Files

| Path | Owner | What |
|---|---|---|
| `/usr/local/lib/gitolite/` | root | gitolite, pinned version |
| `/usr/local/lib/gitofish/` | root | the gitofish binary, gitolite triggers and hooks, `join-runtime-group` |
| `/etc/sudoers.d/gitofish` | root | what the hosting user may run through sudo |
| `/home/gitcontent/repositories/` | `gitcontent` | the bare repos |
| `/var/lib/gitofish/<repo>.git` | `content` | the git dir of each tree: its history. Private. |
| `/var/lib/gitofish/<repo>.lock` | `content` | the repo lock: who is working on the repo |
| `/var/lib/gitofish/claims/<repo>` | `content` | where the repo is checked out (a site, or a submodule of one) |
| `/srv/gitofish/<repo>` | `content`, group = runtime group | the tree |

## The tree

The tree belongs to `content`, with the site's runtime group: folders `2750`, files `0640`,
executables `0750`, unless the repo's [`.gitofish.yml`](../developers/permissions.md) says
otherwise. The runtime user can read, but not write, unless a rule allows it (`uploads: 2770`).

Each git repo needs a `.git` file in the tree pointing to its git dir. The file only holds a
path, and the git dir itself stays unreadable to the runtime user. `GTF_REMOVE_DOT_GIT = true`
deletes it after every deploy, for code that behaves differently inside a git repo.

## When gitofish runs

| When | What |
|---|---|
| before any git operation on a managed repo (push, fetch, clone) | commit and push changes in the tree |
| during a push, before the deploy branch moves | deploy the new commit; a failure rejects the push |
| after a push to `gitolite-admin` | set each repo's `HEAD` to its deploy branch; join new runtime groups |

## Logs

gitofish logs to the journal, as `gitofish`:

```sh
journalctl -t gitofish
```

Every server commit, every deploy, every restored tree, every refused setting is there, with the
repo's name.
