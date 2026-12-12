# 9. The periodic check  [agreed, as built]

Q10. gitofish records a server change (P2) when a git operation runs: a fetch or push SYNCs first.
On a server nobody pushes to for weeks, a file dropped into a website or a changed `/etc/sudoers`
stays unrecorded, and nobody hears of it, for weeks. The periodic check closes that gap:

- a timer SYNCs every managed repo, so a change becomes a `SECURITY` commit within minutes (§9.1,
  §9.2);
- gitofish tells someone about every `SECURITY` commit, through a command the admin configures
  (§9.3). gitofish itself sends no mail and talks to no service.

Both are **opt in** (§9.4): without `watch:` in the installer's configuration there is no timer, and
without `watch.notify` no command runs.

## 9.1 The timer

One systemd timer per gitolite instance, installed and enabled by the installer when the
configuration has `watch:`:
`gitofish-watch-content.timer`, `gitofish-watch-etc.timer`. A timer rather than a cron job: it logs
to the journal like everything else of gitofish, a run never starts while the previous one still
runs, and systemd is on every server the installer supports.

- `OnActiveSec=5min` (after boot, or after the installer starts it), `OnUnitInactiveSec=<interval>`
  (default 15 minutes), `RandomizedDelaySec=1min`.
- The service runs as the instance's **hosting user**, not root: `<gitofish_dir>/<LOCAL_CODE>/watch`,
  a fish script next to the triggers.
- The script asks gitolite which repos have a tree (`gitolite list-phy-repos`, then `gitolite
  git-config <repo> gitolite-options.ENV.GTF_TREE`, as the post-compile trigger does), and for each
  runs `gitofish watch` through the same sudo rule as the triggers, as the file owner (root for the
  etc instance), with the same arguments. The script is installed with the triggers, whether the
  timer is or not. A repo that fails doesn't stop the others; the service then fails, naming them.

No new privilege: the hosting user may already run the binary as the file owner (§5.4).

## 9.2 `gitofish watch`

For one repo:

0. During an upgrade (`/run/gitofish-maintenance`, §3.6), do nothing.
1. Take the repo lock **without waiting**, held by the watch process itself. If an operation holds
   it, skip this repo: that operation SYNCs anyway.
2. SYNC (§2.2), with the usual message: a change found by the timer is a `SECURITY` commit like any
   other.
3. Release the lock.
4. Notify (§9.3).

An error in SYNC (an unmounted disk, a git dir changed by hand, §6) is exactly what someone should
hear about: it is notified too, and logged, once per failure (§6.5). The watch also notifies the
failures that operations wrote down, and an operation that holds the lock too long. Before SYNC, it
runs RECOVER (§6.3) like every operation. The other repos are checked regardless.

## 9.3 Notifications

**What is notified:** every `SECURITY` commit on a repo's deploy branch, whatever found it (the timer,
or a fetch or push), and errors of `gitofish watch`. Not the commits that explain themselves: a
developer's push, apt's (§7.8), the adoption (§7.6), the installer's (§3.6).

Only `gitofish watch` sends notifications, also for the commits that operations made: an operation
never waits on a notification, and there is one place where the command runs. So a `SECURITY` commit
made during a fetch is notified at the next timer run, at most one interval later.

**Which commits are new:** `<git_dirs>/<repo>.notified` holds the last deploy commit the watch
looked at. Each run notifies the `SECURITY` commits between it and the deploy branch, then moves it.
Without the file (the first run), it is written with the deploy commit as it is **before** that run's
SYNC: history from before the watch is not news, but what the first run finds is. When the
notification fails, the file isn't moved: the next run tries again. If the commit in the file is gone
from the history, nothing is notified and the file starts again from the deploy commit (a warning in
the journal). Only the repo itself is looked at, not its submodules: a submodule's `SECURITY` commit
comes with one in the superproject that records it.

**The command** is configured in the server configuration (`gitofish.yml`, `etc.yml`):

```yaml
notify:
  run: [ /usr/bin/curl, -fsS, -H, "Title: {subject}", --data-binary, "@-", "https://ntfy.sh/my-topic" ]
  timeout: 30
```

- It runs as the file owner, like the actions of §8: no shell, the fixed `PATH`, a cleared
  environment, the timeout, its output to the journal.
- In the arguments, `{subject}`, `{repo}` and `{host}` are replaced. `{subject}`: `gitofish: server
  changes in <repo> on <host>`, or for failures (§6.5) `gitofish: <repo> on <host> needs an admin`,
  `… works again`, `… failed, and works again`, `gitofish: actions of <repo> on <host> never ran`.
- On stdin, the text: per commit, its id and the files it changed (`M index.html`, `A evil.php`,
  at most 50, then a count), or the error.
- Environment: `GITOFISH_REPO`, `GITOFISH_HOST`, `GITOFISH_COMMITS` (the ids, space separated).
- One notification per repo per run, with all its new commits.

**Ignored files** (§2.2 SYNC step 4): those that appeared since the last notification are notified,
whatever SYNC found them: `gitofish: ignored files appeared in <repo> on <host>`, the paths on stdin
(at most 50, then a count). `<git_dirs>/<repo>.ignored-notified` holds the list notified last.
Without it (the first run), it starts as the list **before** that run's SYNC, as for commits: what an
earlier SYNC found is not news (it reported it), what the first run finds is. Without either list (no
SYNC yet), it starts empty: every ignored file the first run finds is notified once. A file that is
gone and comes back is notified again. Without `notify`, nothing more: SYNC's warning is in the journal.

**Tracked files the file owner doesn't own** (§2.2 SYNC step 1) are notified the same way, with
`<git_dirs>/<repo>.owners-notified`: `gitofish: files not owned by the file owner in <repo> on
<host>`, each path with its owner.

**Without `notify`:** the journal only, a warning per commit: `gitofish: <repo>: server changes
recorded in <commit>`. Monitoring that reads the journal (logcheck, a journal forwarder) sees that.

The command is how any transport works, without gitofish knowing it. The book gives recipes:

| Transport | Command |
|---|---|
| Phone push (ntfy, no account, can be self-hosted) | `curl -fsS -H "Title: {subject}" --data-binary @- https://ntfy.sh/<topic>` |
| Mail, with an MTA on the server (e.g. `msmtp-mta` relaying to an SMTP account) | `mail -s "{subject}" admin@example.org` |
| Chat (Slack, Matrix, Discord webhooks) | `curl` to the webhook; JSON needs a small script that wraps stdin |
| SMS | the provider's HTTP API, with `curl` |

A secret in the command (a webhook URL, a token) is readable by the file owner, which can read the
server configuration (§5.4).

## 9.4 The installer

```yaml
watch:                 # opt in: without it, no timer
  interval: 15min      # a systemd time span, default 15min
  notify:              # opt in: without it, the journal only
    run: [ … ]         # the program as an absolute path, its arguments
    timeout: 30        # seconds, default 30
```

At the top level of the installer's configuration: both instances use it. The installer writes
`notify` into each server configuration, installs the timer and service units
(`/etc/systemd/system/gitofish-watch-<instance>.{service,timer}`, in the install record) and enables
and restarts the timers. `watch` is changeable when running the installer again (§3.6): removed from
the configuration, the timers are disabled and their units removed.

## 9.5 Tests

- L1: `gitofish watch` commits a change and releases the lock; skips a repo whose lock is held; the
  `.notified` file (first run silent, a fetch's `SECURITY` commit notified by the next watch, apt and
  developer commits not notified, a failing command retried); argument placeholders; a SYNC error
  notified.
- L1: `lock::try_acquire` takes a free or stale lock, never waits for a live holder.
- L3 (`tests/vm/reinstall.fish`): no timer without `watch:`; added by running the installer again,
  the timers of both instances are enabled and active and `notify` is in the server configuration; a
  file dropped into a website and into `/etc` becomes a `SECURITY` commit without any git operation
  (the services started by hand, `systemctl start`), and the notify command (a script that writes its
  subject and stdin to a file) receives it with the file names; a second run sends nothing; `watch:`
  removed, the timers are gone.
