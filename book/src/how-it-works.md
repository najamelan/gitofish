# How gitofish works

## The pieces

```text
 your machine                       the server
 ────────────                       ──────────
 git push ──── ssh ───▶  gitolite ──▶ bare repo  (what you pushed)
                              │
                              ▼
                          gitofish ──▶ tree       (the files that are served)
                                       git dir    (its history, private)
```

- **gitolite** hosts the repos and decides who may push what.
- The **bare repo** is the repo you push to and fetch from.
- The **tree** is the folder your site is served from, for example `/srv/gitofish/website`. It is
  a git checkout of the deploy branch, with its git dir kept elsewhere
  (`/var/lib/gitofish/website.git`), out of reach of the web server.
- **gitofish** runs inside gitolite, on every git operation on a managed repo.

## The deploy branch

Each managed repo deploys exactly **one branch** to exactly **one tree**. By default the branch
is called `deploy`, so that it doesn't get mixed up with `main`. Other branches can live in the
same repo; gitofish ignores them.

## What happens on a push

1. **Before** gitolite lets your push in, gitofish looks at the tree. If anything changed on the
   server, it commits that change and pushes it to the bare repo's deploy branch. Your push is
   then no longer a fast-forward, and git rejects it: see
   [Changes on the server](developers/server-changes.md).
2. Your commit arrives. **Before** the deploy branch moves, gitofish checks your commit out into
   the tree, with its submodules, and sets the permissions from `.gitofish.yml`.
3. If any of that fails, gitofish puts the tree back exactly as it was, and **your push fails**.
   The deploy branch doesn't move. The tree and the deploy branch never disagree.
4. If it worked, the deploy branch moves, and your push succeeds.

## What happens on a fetch

The same as step 1: a fetch or clone first commits anything that changed on the server. So
`git fetch` is also how you check a server: if the deploy branch has a new commit called
`SECURITY: New/Modified files appeared on server`, someone changed files there.

## The rules gitofish follows

- **The tree is the truth.** The deploy branch always shows exactly what is deployed. If the
  two differ, gitofish records the tree, and even rewinds the deploy branch to it if needed.
- **Fast-forward only.** You can't rewind or delete the deploy branch. You build on what is
  deployed, including changes made on the server.
- **`git add --all`.** Every file in the tree counts, except what `.gitignore` excludes.
- **One operation at a time.** Two pushes to the same repo never overlap: the second waits.
- **Fail closed.** When something is wrong or unexpected, gitofish refuses and says why,
  rather than guessing.
