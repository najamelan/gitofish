# Your first deploy

Your administrator gives you:

- access to the gitolite server: your ssh public key is in gitolite;
- the address: the hosting user and the server, `gitcontent@server.example.org` by default;
- the name of your repo, for example `website`, and its deploy branch if it isn't `deploy`.

## Push

Add the server as a remote and push your deploy branch:

```sh
git remote add live gitcontent@server.example.org:website
git push live deploy
```

If your work is on another branch, push it to the deploy branch:

```sh
git push live main:deploy
```

On the first push, gitofish creates the tree and checks your commit out. Your site is live.

The first push also prints a warning from gitolite, `ref create/delete ignored for purposes of
merge-check`: it only means that the branch is new. It doesn't come back.

## What the server needs from your repo

Nothing, in the simplest case. Two things come up soon, though:

- **Uploads and other files the site writes itself** must be excluded in `.gitignore`. Otherwise
  every upload is a [change on the server](server-changes.md) that blocks your next push.
- **Folders the site writes to** need write permission for the web server. That goes in
  [`.gitofish.yml`](permissions.md).

A typical start:

```text
# .gitignore
uploads/*
!uploads/.keep
```

```yaml
# .gitofish.yml
permissions:
  uploads: 2770

ignored_quiet: [ "uploads/**" ]
```

`uploads/.keep` is an empty file, committed so that the folder exists. `ignored_quiet` stops gitofish
from telling you about every upload: it reports other [ignored files](permissions.md#ignored-files)
that appear in the tree. Better still, keep uploads outside the tree, and the code read-only.

## The tree must be new

gitofish only deploys into a folder that doesn't exist yet, or is empty. It refuses to deploy over
existing files: they would be lost. If your administrator created the folder for you, it is empty
and that is fine.
