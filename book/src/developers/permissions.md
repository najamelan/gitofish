# Permissions: `.gitofish.yml`

git stores your files' contents, not their permissions (only whether a file is executable). On
the server, gitofish gives every file and folder of the tree a mode, after every deploy:

| | Default | Meaning |
|---|---|---|
| folders | `2750` | the web server may read and enter them; new files inside keep the site's group |
| files | `0640` | the web server may read them |
| executable files | `0750` | as committed with the executable bit |

Everything belongs to the server's file owner, with the site's **runtime group**: the group of
the web server or PHP pool that runs the site. Others get nothing.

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

Files the web server creates belong to the web server's user. gitofish leaves them alone.

## The executable bit

git records whether a file is executable. If a rule makes a file executable that you didn't
commit as executable (or the other way round), the server and your repo disagree: the first deploy
records the server's version in a `SECURITY` commit. Merge it once, or fix the rule, and they agree
from then on. Simplest: commit scripts as executable (`git update-index --chmod=+x run.sh`).

## When it fails

An invalid `.gitofish.yml`, a path that doesn't exist, or a mode that can't be set fails the
deploy. The tree goes back to the previous version, with that version's permissions, and your push
fails with the reason.
