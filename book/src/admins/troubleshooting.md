# Troubleshooting

Start with the log: `journalctl -t gitofish`. gitofish fails closed: when it refuses something,
the message says what and why, and nothing was changed.

## A push hangs

Another operation on the same repo holds the lock, and the push waits for it. The lock file
`/var/lib/gitofish/<repo>.lock` names the holder. A lock held by a process that is gone is free
again: there is nothing to clean up.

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

## A new repo's first push fails: the runtime group

The file owner isn't in the repo's runtime group. Check the output of your last `gitolite-admin`
push and the log: the group may be missing, or refused (not in `runtime_groups`, or a group with
root rights).
