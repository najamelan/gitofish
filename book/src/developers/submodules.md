# Submodules

gitofish deploys submodules, recursively, each at exactly the commit your superproject records.

## Setting up

Each submodule is a repo on the same gitolite server. Add it with a **relative URL**:

```sh
git submodule add -b deploy ../css css
```

`../css` means "the repo `css` next to this one". gitofish refuses any other URL (a path on the
server, another host): it only fetches through gitolite.

Your administrator has to create the submodule's repo with the right access rules (see
[Repos and developers](../admins/adding-a-repo.md)). It needs no tree of its own.

## Deploying a change in a submodule

Push the submodule first, then the superproject that points to the new commit:

```sh
cd css
git commit -am "new colours"
git push origin deploy
cd ..
git commit -am "css: new colours"
git push live deploy
```

The submodule's commit doesn't even need to be on a branch: gitofish fetches it by its hash. It
must be in the submodule's repo on the server, though. If you forget to push it, the deploy fails
and so does your push.

## Adding, removing, moving

- A **new** submodule is set up on the server by the push that adds it.
- A **removed** submodule is deleted from the tree, files and history.
- A **moved** submodule (same name in `.gitmodules`, another path) moves on the server too.

## Server changes in a submodule

They are committed in the submodule first, then in the superproject, which records the
submodule's new commit. Both are pushed to their repos. Fetch and merge both:

```sh
git fetch live
cd css && git fetch origin && git merge origin/deploy && cd ..
git merge live/deploy
```

A server commit in a submodule can replace commits you pushed to the submodule's deploy branch but
haven't deployed yet: the deployed files win. Your commits are still in your local repo.

## One place only

**A repo is checked out in one place only:** as one site, or as one submodule of one site. Two
checkouts would both record their server changes on the same deploy branch, and overwrite each
other's. If two sites need the same code, use two repos.

gitofish enforces it. Using a repo a second time fails the push with:

```text
the repo 'css' is checked out at 'website/css' already: a repo is checked out in one place only,
use another repo for 'blog/css'
```

Removing the submodule from the first site frees the repo.
