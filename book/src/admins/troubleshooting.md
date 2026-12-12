# Troubleshooting

Start with the log: `journalctl -t gitofish`. gitofish fails closed: when it refuses something,
the message says what and why, and nothing was changed.

## A push hangs

Another operation on the same repo holds the lock, and the push waits for it, for 10 minutes at most
(`lock_timeout` in the installer's configuration). The lock file `/var/lib/gitofish/<repo>.lock` names
the holder: the pid of its `gitolite-shell`. A lock held by a process that is gone is free again:
there is nothing to clean up. With the periodic check on, you are told about an operation that holds
the lock longer than that.

## A deploy that didn't end

A push changes the tree before git moves the branch. If the server crashes in between, or git can't
move the branch (a full disk), gitofish finds the deploy record `/var/lib/gitofish/<repo>.deploy` at
the next operation: if the branch moved, the deploy stays; if not, the previous version is put back.
You only see warnings in the log.

If putting it back fails, every operation on the repo fails, with the reason, and tries again: fix the
reason (often a full disk or a file gitofish may not change), and the next push or fetch finishes the
job. If you would rather repair the tree by hand: make the tree and its git dir match the bare repo's
deploy branch, then delete the record.

If the branch moved but the deploy's checks and reloads never ran, the log says so, and so does a
notification when the periodic check is on: run them by hand if they are still needed.

## Locked out after a crash during an `/etc` deploy

A push to `/etc` makes its files live before the checks run, and before a rejected push is undone. If
the server crashes in that moment, a broken `sshd_config` or `sudoers` can stay live: sshd won't start
at boot, and nobody can log in to push or fetch. From the server's console, as root:

```sh
/usr/local/lib/gitofish/gitofish --config /etc/gitofish/etc.yml recover \
	--repo etc --tree /etc --git-dir /var/lib/gitofish-etc/etc.git --branch deploy
```

It finishes or undoes the deploy, as the next push or fetch would (use your deploy branch's name), and
does nothing else. Then start sshd: `systemctl start ssh`.

## A user that no longer exists

When a push to `/etc` is rejected and the previous version is put back, a rule of that version may name
a user or group that has been deleted since. Its files keep their owner, with a warning in the log,
and the rest is put back. The next push must fix the rule: a push whose rules name a user the server
doesn't have is refused.

## "failed to update ref", and every push after it fails

git can leave its lock `refs/heads/<branch>.lock` in the bare repo when it fails to move a branch.
gitofish can't remove it: it belongs to the hosting user. Check that nothing is running on the repo,
then delete it:

```sh
sudo rm /home/gitcontent/repositories/<repo>.git/refs/heads/deploy.lock
```

## Stale git locks

A crashed run can leave `index.lock` and similar files in a git dir. gitofish removes them
itself, with a warning in the log, at the start of its next operation on the repo: only gitofish
works in the git dirs, and only one operation at a time.

## "the git dir's config has '…', which gitofish doesn't set"

Someone changed the git dir's configuration by hand. gitofish only accepts what it wrote itself:
other settings could hide changes from it (`core.excludesFile`, `core.fileMode = false`,
`include.path`, …). Look at who changed it and why, then remove the setting:

```sh
sudo -u content git --git-dir=/var/lib/gitofish/website.git config --unset <key>
```

The same holds for a submodule's git dir, under `<git dir>/modules/<name>`.

## "info/exclude has rules" (or info/attributes)

The same idea: rules in these files would hide files or change how they are read. Empty them, or
leave only comments.

## "a git repo appeared in the tree at '…'"

Someone ran `git init` (or unpacked a repo) inside the site. Its files would be invisible in git.
Look at what it is, then remove its `.git` folder, or the whole folder.

## "the tree … is missing" or "every file of … is gone"

The tree is missing or empty, but it was deployed before. Usually a disk that isn't mounted, or a
restore that hasn't run. Fix that, and gitofish carries on.

To start over instead, remove the tree and the git dir; the next push deploys afresh:

```sh
rm -rf /srv/gitofish/website /var/lib/gitofish/website.git
```

## "the repo '…' is checked out at '…' already"

A repo is checked out in one place only. If the place named in the message no longer exists (a
site you removed by hand), delete the claim file the message names.

## A deploy fails with "Permission denied"

gitofish only changes files that `content` owns. A file the runtime user created (an upload) in a
place where the new commit puts a file of its own can't be replaced. Move or delete the server's
file, then push again.

## "the group of … path(s) was changed on the server"

Someone changed the group of files in the tree. A file with another site's group can be read by that
site, so gitofish refuses every git operation until you have looked at it. Find out who did it and
why, then give the files back the runtime group the message names:

```text
chgrp www-data /srv/gitofish/website/lib/a.php
```

The next deploy also sets it, but a deploy needs a push, and the push fails first.

## "tracked files the file owner doesn't own"

A file of the repo belongs to someone other than `content`, often `root` after an edit as root.
gitofish can't change it at deploys, or record its mode. Give it back (`chown content`), or leave it,
if that is what you want: gitofish reports each file once.

## A new repo's first push fails: the runtime group

The file owner isn't in the repo's runtime group. Check the output of your last `gitolite-admin`
push and the log: the group may be missing, or refused (not in `runtime_groups`, or a group with
root rights).
