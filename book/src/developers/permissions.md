# Permissions: `.gitofish.yml`

git stores your files' contents, not their permissions (only whether a file is executable). On
the server, gitofish gives every file and folder of the tree a mode, after every deploy:

| | Default | Meaning |
|---|---|---|
| folders | `2750` | the web server may read and enter them; new files inside keep the site's group |
| files | `0640` | the web server may read them |
| executable files | `0750` | as committed with the executable bit |

Everything belongs to the server's file owner, with the site's **runtime group**: the group of
the web server or PHP pool that runs the site. Others get nothing. Every deploy sets the group again,
on every file the file owner owns.

## Changing the defaults

Put `.gitofish.yml` at the root of your repo:

```yaml
permissions:
  uploads    : 2770     # the web server may write here
  config.php : 0600     # not even the web server may read it
  "**/*.sh"  : 0750     # scripts
```

Each key is a path or a pattern, relative to the root of the repo. Each value is a mode.

**Paths and patterns**

- Folders are separated by `/`. No leading `/`, no `..`.
- `*` matches within a name, `?` matches one character, `**` matches any number of folders,
  including none: `uploads/**` is `uploads` and everything in it.
- A key that starts with `*` must be quoted (`"**/*.sh"`): YAML reserves a leading `*`.
- A path without `*` or `?` must exist in the tree, or the deploy fails. That catches typos.
- Paths may reach into submodules (`css/secret.css`). A submodule's own `.gitofish.yml` is
  ignored.

**Modes**

- Octal digits, with or without quotes: `2770`, `0640`, `"0640"`.
- YAML's own notations (`0o640`, `0x1a0`) are refused: they would mean another mode.
- Allowed: read, write and execute for the owner and the group; read and execute for others;
  setgid and sticky on folders. Refused: setuid, and write for others.

**Rules**

- When several rules match a path, the **last** one wins.
- One rule covers files and folders. On a folder, read also allows entering it, the owner always
  has full access, and setgid is always set. So `"**": 0640` gives files `0640` and folders
  `2750`.
- Removing a rule puts its paths back to the default at the next deploy.
- gitofish reads `.gitofish.yml` from the commit it deploys, never from the server's copy.

## Uploads

A folder the site writes to needs `2770`, and must be excluded in `.gitignore`. Otherwise each
upload is a [change on the server](server-changes.md):

```text
# .gitignore
uploads/*
!uploads/.keep
```

Files the web server creates belong to the web server's user. gitofish leaves them alone: it doesn't
set their modes, and since `.gitignore` excludes them, it doesn't report their owner either.

## Ignored files

git doesn't see files that `.gitignore` excludes, so a file someone put there would go unnoticed.
gitofish never commits them either, but it lists them, and tells you about each one the first time
it shows up, on your fetch or push:

```text
gitofish: website: ignored files appeared in the tree, not recorded by git:
  uploads/shell.php
```

With the [periodic check](../admins/the-server.md#the-periodic-check), the admin is notified too.

A folder that is meant to fill up, like uploads or a cache, would warn at every new file. Keep it
outside the code if you can; otherwise tell gitofish to keep quiet about it:

```yaml
# .gitofish.yml
ignored_quiet: [ "uploads/**", "wp-content/cache/**" ]
```

The entries are paths or patterns, as for permissions.

## Modes changed on the server

Before every git operation, gitofish compares the mode of each file and folder your repo tracks with
what `.gitofish.yml` gives it. If someone ran `chmod 0644 wp-config.php` on the server, the next
[`SECURITY` commit](server-changes.md) appends an exact rule, so that the file again says what is on
disk:

```yaml
  # Recorded by gitofish: changed on the server.
  "wp-config.php": 0644
```

Look at it in `git show origin/deploy`. Then:

- **to undo the change on the server:** merge, delete the recorded line, commit, push. The deploy puts
  the mode from your rules back;
- **to keep it:** merge, and move the line where you want it, or leave it.

A file created on the server gets its rule in the same commit, unless its mode is the default or what
your rules give it. A file deleted on the server takes its rule with it.

A mode no rule can express (setuid, write for others, setgid on a file, a folder its owner can't
enter) fails every git operation until someone has looked at it:

```text
/srv/gitofish/website/foo.php: mode 0666 was set on the server, and .gitofish.yml can't express it …
```

## Groups and owners changed on the server

**A changed group fails every git operation,** naming the paths. The group decides which site may read
a file: one site's file given to another site's group would be readable by that other site. Only an
admin can set it back (`chgrp`); your fetch or push works again once that is done:

```text
the group of 1 path(s) was changed on the server, it must be the runtime group 'www-data':
/srv/gitofish/website/lib/a.php (content). … set the group back (chgrp)
```

**A tracked file someone else owns** (`root`, after an admin edited it) is reported, the first time it
shows up, like an ignored file. gitofish can't change it, and won't record its mode:

```text
gitofish: website: tracked files the file owner doesn't own:
  lib/a.php (root)
```

## The executable bit

git records whether a file is executable. If a rule makes a file executable that you didn't
commit as executable (or the other way round), the server and your repo disagree: the first deploy
records the server's version in a `SECURITY` commit. Merge it once, or fix the rule, and they agree
from then on. Simplest: commit scripts as executable (`git update-index --chmod=+x run.sh`).

## When it fails

An invalid `.gitofish.yml`, a path that doesn't exist, or a mode that can't be set fails the
deploy. The tree goes back to the previous version, with that version's permissions, and your push
fails with the reason.

## In `/etc`: owners too

This section is for the `/etc` repo of the [etc module](../admins/etc.md).

In the `/etc` repo, gitofish runs as root, so `.gitofish.yml` also sets **owners and groups**, after
the mode:

```yaml
permissions:
  "**"                  : 0644              # most of /etc
  shadow                : 0640 :shadow      # group shadow
  sudoers               : 0440
  "sudoers.d/*"         : 0440
  postfix/sasl_passwd.db: 0600 postfix      # owner postfix
  ssl/private           : 0710 root:ssl-cert
```

- **`<mode> <owner>:<group>`**: `root:shadow` sets both, `postfix` only the owner, `:shadow` only the
  group. What isn't named is `root`.
- Names are users and groups of the server. A name the server doesn't have fails the deploy.
- In a website's repo, an owner is an error: gitofish can't change owners there.

What is different from a website's repo:

| | A website | `/etc` |
|---|---|---|
| a path no rule matches | files `0640`, executables `0750`, folders `2750`, owned by the site's user and group | files `0600`, executables `0700`, folders `0700`, `root:root` |
| which paths | every file the site's user owns, tracked or not | **tracked files** and their folders only: ignored files like `mtab` or `ld.so.cache` keep their modes |
| changed on the server | modes recorded, a changed group fails, another owner is reported | modes and owners recorded |
| folders | setgid always set | setgid only when a rule says so (`2755`) |
| a literal path | must exist | must be **tracked** |

**A file you add without a rule is `0600 root:root`**: readable by root only. If a service reads it as
another user, add a rule for it in the same commit. Executable files (committed with the executable
bit) get `0700`.

When you first clone `/etc`, its `.gitofish.yml` already describes it: the installer wrote it from the
server's state: one line for every file or folder that differs from the defaults above. There is no
pattern like `"**": 0644`, so a file you add later gets the defaults, until you write one.

### Owners and modes changed on the server

In `/etc`, gitofish also watches owners and modes. Before every git operation, it compares each tracked
path with what `.gitofish.yml` says. If someone ran `chmod 0644 /etc/shadow` on the server, the next
`SECURITY` commit appends an exact rule to `.gitofish.yml`, so that the file again says what is on
disk:

```yaml
  # Recorded by gitofish: changed on the server.
  "shadow": 0644 :shadow
```

Look at it in `git show live/deploy`. Then:

- **to undo the change on the server:** merge, delete the recorded line, commit, push. The deploy puts
  the mode from your rules back;
- **to keep it:** merge, and move the line where you want it, or leave it.

A file created on the server gets its rule in the same commit, unless its mode and owner are already
what your rules give it. A file deleted on the server takes its rule with it: the commit that deletes
`/etc/foo.conf` also removes the line `foo.conf: …` from `.gitofish.yml`.

**Some modes can't be recorded,** because a rule can't express them: setuid, write for others, setgid
on a file. If such a mode appears in `/etc`, every git operation fails until an admin has looked at it:

```text
/etc/foo: mode 4755 was set on the server, and .gitofish.yml can't express it …
```

A `.gitofish.yml` broken on the server (it doesn't parse) is left as it is: the changes are committed
without rules, and your next push, with a fixed file, applies it.

**Every clone of `/etc` holds secrets:** the password hashes in `shadow`, passwords in configuration
files. Keep it as private as `/etc` itself: clone it into a folder only you can read, with `umask 077`.

