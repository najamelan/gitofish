# Error messages

When gitofish refuses something, your push or fetch fails, and git shows the reason on a line that
starts with `remote: gitofish:` or `gitofish:`. After a failed push, **nothing changed on the
server**: the deploy branch didn't move, and the tree is as it was before.

A failed push usually ends with git's own lines, which say nothing more:

```text
fatal: ref updates aborted by hook
send-pack: unexpected disconnect while reading sideband packet
fatal: the remote end hung up unexpectedly
```

Look for the `gitofish:` line above them.

## Pushing

**`! [rejected] deploy -> deploy (fetch first)`**
: Not gitofish's own message, but its doing: something changed on the server and was committed.
  Fetch, look, merge, push again. See [Changes on the server](server-changes.md).

**`files changed on the server during the push and are committed now: fetch, merge and push again`**
: The same, found at the last moment, just before the deploy.

**`… is not a fast-forward of …: refusing to deploy it`**
: Your commit doesn't build on what is deployed. Merge the deploy branch first. Force pushes are
  never accepted.

**`refusing to delete the deploy branch of '…'`**
: The deploy branch can't be deleted.

**`the tree … exists and is not empty: refusing to deploy into it`**
: The first push of a repo goes into a folder that already has files. Ask your administrator to
  empty or move it.

**`deploying …, the tree is restored to …: …`**
: The deploy itself failed, for the reason at the end of the line, and the tree went back to the
  previous version. A typical reason: `could not open '…' for writing: Permission denied`, a file
  or folder on the server that gitofish may not change (see your administrator).

**`deploying … to a new tree (its files are left as they are): …`**
: The first push of a repo failed. The files it got as far as writing stay, but nothing counts as
  deployed: fix the reason and push again, which overwrites them.

**`deploying …, and restoring the tree to … failed too: …`**
: The deploy failed, and putting the previous version back failed as well. The tree is in between,
  and every operation on the repo fails until your administrator has fixed the cause: gitofish
  tries the restore again each time. See
  [Troubleshooting](../admins/troubleshooting.md#a-deploy-that-didnt-end).

**You pressed Ctrl-C during a push**
: The push goes on without you: gitofish never stops a deploy halfway. Run `git fetch` to see
  whether it landed.

## Submodules

**`the submodule URL '…' doesn't lead to a gitolite repo (use a relative URL like ../repo)`**
: See [Submodules](submodules.md#setting-up).

**`the repo '…' is checked out at '…' already: a repo is checked out in one place only, …`**
: The repo is already used by another site or submodule. Use another repo. See
  [One place only](submodules.md#one-place-only).

**An error about fetching a submodule commit**
: The commit your superproject records isn't in the submodule's repo on the server. Push the
  submodule first.

## `.gitofish.yml`

**`'…' in .gitofish.yml doesn't exist in the tree`**
: A path without wildcards must exist. Check for typos, or use a pattern. For a folder: git keeps no
  empty folder, so commit a file in it, an empty `.keep` say, as the WordPress tutorial does for
  `wp-content/uploads`.

**`'…' in .gitofish.yml is a symlink`**
: gitofish never follows symlinks, and won't set the mode of one either.

**`'…' is not an octal mode like "0640"`**, **`'…': setuid is not allowed`**,
**`'…': write for others is not allowed`**, **`'…' has bits that are not allowed`**
: See [Modes](permissions.md#changing-the-defaults).

**`'…': '**' must be a whole path component`**, **`'…': paths are relative to the tree, …`**
: See [Paths and patterns](permissions.md#changing-the-defaults).

**`'…' in .gitofish.yml: owners can only be set in a tree that belongs to root`**
: Owners are for the `/etc` repo only. See [In `/etc`](permissions.md#in-etc-owners-too).

**`'…' in .gitofish.yml: no user '…' on this server`**, **`… no group '…' on this server`**
: A rule names a user or group the server doesn't have. Create it first (with the package that needs
  it), or fix the name. Checked before anything changes: `/etc` is left as it was.

**`'…' in .gitofish.yml is not a tracked path`**
: In `/etc`, a path without wildcards must be a file or folder in the commit. Check for typos. Checked
  before anything changes, as is an owner in a website's `.gitofish.yml`.

**`… has submodules: a tree that belongs to root can't have them`**
: The `/etc` repo can't have submodules.

**`the sudoers validator rejected …`**, **`the sshd validator rejected …`**
: You pushed a `sudoers` or `sshd_config` (or one of their includes) that doesn't validate: it would
  lock people out. `/etc` is left as it was. The message ends with what `visudo` or `sshd` said. See
  [What a push can't break](../admins/etc.md#what-a-push-cant-break).

**`the check of on_deploy '…' failed (…)`**
: A check, built in or yours, refused the push: `nginx -t` for a broken nginx configuration, for
  example. Its output follows. `/etc` is left as it was. See
  [Reloads, and your own checks](../admins/etc.md#reloads-and-your-own-checks).

**`on_deploy '…': no program '…'`**
: An entry of yours names a program the server doesn't have. Check for typos, or install it.

**`on_deploy in .gitofish.yml: checks and actions exist only in the etc module, for now`**
: A website's repo can't run commands on the server yet. Build before you push, and reload by hand.

**`gitofish: …: failed (…). The deploy stays`**
: Not an error of the push: it succeeded, but a reload after it failed. Its output is just above. Fix
  it with another push, or on the server.

**`…: mode … was set on the server, and .gitofish.yml can't express it …`**
: Someone set a mode in `/etc` that a rule can't express (setuid, write for others). Every operation
  fails until an admin looks at it. See
  [Owners and modes changed on the server](permissions.md#owners-and-modes-changed-on-the-server).

## Any operation (push, fetch, clone)

These come from the check before every operation. They need your administrator: they mean the
server is not in the state gitofish expects, and it refuses to guess.

**`a git repo appeared in the tree at '…': its files would be hidden from the developer, remove its .git`**
: Someone created a git repo inside the site. Its files would be invisible in git.

**`every file of … is gone: an unmounted disk? Refusing to record it as deleted`**
: The tree is empty, but it was deployed. Probably a disk that isn't mounted.

**`the tree … of '…' is missing, but it was deployed before (its git dir exists): …`**
: The tree folder doesn't exist. Restore it, or remove the git dir named in the message to deploy
  afresh with the next push.

**`the git dir's config has '…', which gitofish doesn't set: refusing to work with it`**,
**`… has rules: they would hide files or change how they are read`**
: Someone changed the git dir on the server by hand, in a way that could hide changes. See
  [Troubleshooting](../admins/troubleshooting.md).

**`gitofish: waiting for another operation on '…' to finish (transaction …)`**
: Not an error. Someone else's push or fetch is running; yours continues when it is done.

**`….lock is busy: transaction … has held it for …, giving up after …`**
: Another operation has run longer than yours waits (10 minutes, unless your administrator changed
  it). It may hang: see your administrator.

**`'…' has the record of a deploy that didn't end`**, **`restoring … after a deploy of … that didn't end`**
: A push was interrupted (the server crashed, or git failed to move the branch after the deploy), and
  gitofish couldn't undo it. Your administrator has to look: see
  [Troubleshooting](../admins/troubleshooting.md#a-deploy-that-didnt-end).

**`gitofish is being upgraded on this server, try again in a minute`**
: Your administrator is running the installer to upgrade gitofish. Nothing was done: run the same
  command again once the upgrade is over.
