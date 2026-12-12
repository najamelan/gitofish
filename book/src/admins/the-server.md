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
| `/var/lib/gitofish/<repo>.deploy` | `content` | during a push: the deploy record, how far it got |
| `/var/lib/gitofish/<repo>.failed` | `content` | the last failure that needs you, until an operation succeeds |
| `/var/lib/gitofish/<repo>.ignored` | `content` | the [ignored files](../developers/permissions.md#ignored-files) the last operation found |
| `/var/lib/gitofish/<repo>.owners` | `content` | the [tracked files `content` doesn't own](../developers/permissions.md#groups-and-owners-changed-on-the-server), with their owner, as the last operation found them |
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
| every 15 minutes, if you turned on the periodic check | commit and push changes in each tree, notify new server changes |

## Logs

gitofish logs to the journal, as `gitofish`:

```sh
journalctl -t gitofish
```

Every server commit, every deploy, every restored tree, every refused setting is there, with the
repo's name.

## The periodic check

gitofish records a change on the server when someone fetches or pushes. If nobody does for weeks, a
file dropped into a site waits that long to be noticed. The periodic check is a timer that records
changes without waiting for a git operation, and tells you about them. It is off unless you turn it
on, in the installer's configuration:

```yaml
watch:
  interval: 15min          # default
  notify:
    run: [ /usr/bin/curl, -fsS, -H, "Title: {subject}", --data-binary, "@-", "https://ntfy.sh/a-long-random-topic" ]
```

Run the installer again to apply it ([Running it again](installing.md#running-it-again)). Without
`notify`, a change is a warning in the journal only (`journalctl -t gitofish`).

You get a notification for every `SECURITY` commit: a change nobody pushed, found by the timer or by
someone's fetch, with the files it changed. Not for pushes, package installs or the installer's own
commits. If something needs you (a disk not mounted, a git dir changed by hand, a push that hangs,
a deploy that couldn't be undone), you hear about that too, whether the check or someone's push ran
into it: once, and once more when it works again. Reloads of a deploy that never ran are notified
as well, and so are files that appear in a site where `.gitignore` hides them from git
([Ignored files](../developers/permissions.md#ignored-files)), and tracked files of a site that
`content` doesn't own ([Groups and owners](../developers/permissions.md#groups-and-owners-changed-on-the-server)).

`notify` runs a program, with no shell: `{subject}`, `{repo}` and `{host}` in its arguments are
filled in, and the text comes on its standard input. gitofish doesn't send mail or talk to any service
itself, so anything you can reach with a command works:

| How | `run` |
|---|---|
| a push notification on your phone, with [ntfy](https://ntfy.sh) (no account; the topic name is the secret, or host your own) | `[ /usr/bin/curl, -fsS, -H, "Title: {subject}", --data-binary, "@-", "https://ntfy.sh/<topic>" ]` |
| mail, if the server can send it (`msmtp-mta` relays through an SMTP account you have) | `[ /usr/bin/mail, -s, "{subject}", "you@example.org" ]` |
| a chat webhook (Slack, Matrix, Discord) | a small script of yours that wraps the text in the JSON the webhook wants, then `curl` |
| a text message | your provider's HTTP API, with `curl` |

The command runs as the file owner (`content`, or `root` for `/etc`), which can read the server
configuration it is in: a token in it is safe from the sites' runtime users, not from the server's
administrators.

The timers are `gitofish-watch-content.timer` and `gitofish-watch-etc.timer`. To check now instead
of waiting:

```sh
sudo systemctl start gitofish-watch-content.service
```

The periodic check is best effort: what stops it from running (the timer disabled, gitolite broken,
sudo refused) can't be notified through it. Such a run fails, and so does its service: look for it with
`systemctl --failed`. A repo that takes longer than 10 minutes is stopped, counts as failed, and the
other repos are still checked.
