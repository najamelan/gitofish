# Changes on the server

Files in the tree can change without a push: someone edits a file over ssh, the site writes a
cache file that isn't in `.gitignore`, or an attacker drops a script. gitofish never hides such a
change, and never deploys over it.

## What you see

Before every git operation on the repo, gitofish commits whatever changed, as the server's user,
with the message:

```text
SECURITY: New/Modified files appeared on server
```

and pushes it to the deploy branch. Your next push is then rejected, by git itself:

```text
 ! [rejected]        deploy -> deploy (fetch first)
error: failed to push some refs to 'gitcontent@server.example.org:website'
hint: Updates were rejected because the remote contains work that you do not
hint: have locally.
```

## What to do

Fetch, look at the change, and merge it:

```sh
git fetch live
git show live/deploy          # what changed on the server?
git merge live/deploy
git push live deploy
```

**Look at the change before you merge it.** If it is legitimate (an admin's quick fix, a file the
site writes), merge it, and add generated files to `.gitignore`. If it isn't, merge it anyway, then
remove the bad files in a commit of your own and push: that cleans the server. The `SECURITY`
commit stays in the history as a record.

## Changes during a push

The server may change between the check before your push and the deploy itself. gitofish checks
again just before deploying. If it finds changes then, it commits them and fails your push with:

```text
gitofish: files changed on the server during the push and are committed now: fetch, merge and push again
```

Do exactly that.

## What counts as a change

Everything git would record with `git add --all`: new, changed and deleted files, and a changed
executable bit. Files matched by `.gitignore` don't count, but gitofish
[tells you about them](permissions.md#ignored-files).

git doesn't track other modes, owners or groups. gitofish records a changed mode in `.gitofish.yml`, in
the same commit, refuses a changed group, and reports a file someone else owns: see
[Modes changed on the server](permissions.md#modes-changed-on-the-server).

## What gitofish refuses to record

- **A git repo inside the tree** (a folder with its own `.git`). git would record only a pointer
  to it, and its files would stay invisible to you. gitofish fails until it is removed.
- **A tree that is empty or gone,** after it was deployed. That looks exactly like a disk that
  isn't mounted. gitofish fails instead of recording "every file deleted". Your administrator has
  to look at the server.
- **A changed group, or a mode `.gitofish.yml` can't express,** as described in
  [Permissions](permissions.md#groups-and-owners-changed-on-the-server).
