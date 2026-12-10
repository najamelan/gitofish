# 6. Failures and hardening  [agreed, as built]

The happy path (§2, §7, §8, §9) says what happens when every step succeeds. This section walks
through every step again and asks: "what if this fails, and what should happen then?". A failure
is anything that stops a step:

- **an error** the code sees: disk full, a permission, a broken file, a refusal by gitolite;
- **a crash:** the process is killed, or the power goes, between any two steps;
- **a hang:** a step that never ends;
- **a broken environment:** sudo, a missing binary, an unreadable configuration.

The walk is done in parts: the fetch and push path first (§6.1), then the etc module, the periodic
check, and the installer (still to do). The etc module is §6.7. Each part is agreed here first, then built and tested.

## Principles  [agreed]

- **F1. Every failure ends in a known state.** Either nothing changed, or the change was undone, or
  what is left is written down so that the next operation finishes or undoes it (§6.3). Never a tree
  in a state nobody knows about.
- **F2. Crashes are failures too.** Whatever must hold across a crash is written to disk before the
  change it protects, and the next operation that takes the lock acts on it. P8 holds when the
  process dies, not only when it returns an error.
- **F3. The next operation heals what it can.** A failure that time or a retry fixes (a stale lock,
  a stale git lock, a server commit not pushed yet, an interrupted deploy) is fixed by the next
  operation, with a warning in the journal. A failure that needs an admin fails every operation with
  the same message until it is fixed (P6), never drifting into something else.
- **F4. Nothing waits forever** (§6.4): waiting for the lock has a limit, and so has every program
  gitofish runs and every connection to gitolite.
- **F5. Reporting never breaks the work.** A developer who pressed Ctrl-C, a full journal or a
  failing notification command never stops a deploy or a restore halfway: writing a message can fail
  without failing the step.
- **F6. Who hears about it** depends on who can fix it (§6.5):
  - **a refusal** is the developer's to fix: a push that isn't a fast-forward, a failed check or
    validator, a broken `.gitofish.yml`, a submodule URL outside gitolite. The developer gets the
    reason on stderr, and the journal the details, as now.
  - **a failure that needs an admin**, or that may mean someone tampered with the server: the
    developer and the journal as above, and the admin through the notification command (§9.3), when
    one is configured.

## 6.1 The fetch and push path  [agreed, as built]

Every step of §2 in order, with what can fail there. "Refusal" and "admin" are the classes of F6.
"Untouched" means the tree, its git dirs and the bare repo are as before. The E-numbers of the first
catalogue are kept; E15 and up are new.

### The PRE_GIT trigger and LOCK

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E14 | `sudo` to the file owner fails, the binary is missing or fails to start, the server configuration is unreadable or invalid | The trigger fails, so does the operation. No lock was taken, nothing changed. Every operation of the instance fails the same way until it is fixed. | admin |
| E15 | The upgrade marker `/run/gitofish-maintenance` exists (§3.6) | Refused with "try again in a minute". Nothing changed. | (none) |
| E9  | The lock is held by a live operation | Wait, up to the limit (§6.4); then fail, naming the holder and since when it holds the lock. Nothing changed. | admin, when the limit is reached |
| E16 | The lock file can't be read or written (disk full, permissions on the git dirs) | Fail. Nothing changed. | admin |
| E17 | `/proc` is mounted `hidepid`: the holder's process can't be seen | Fail (§2.4). | admin |
| E18 | The lock holder died (gitolite-shell killed, a crash, Ctrl-C at the wrong time) | The lock is stale and is taken over (§2.4). Then the deploy record is looked at (§6.3) before anything else. | (healed) |

### SYNC (in PRE_GIT, POST_GIT, the timer, apt and `gitofish commit`)

SYNC never runs while a deploy record says that a deploy didn't land (§6.3): it would record a
half-finished checkout as a server change. The record is dealt with first.

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E1  | The tree is missing, or every tracked file is gone at once (Q28) | Fail, nothing is committed. | admin |
| E2  | The git dir is missing or corrupt, or not a tree gitofish made (§2.4) | Fail. | admin |
| E3  | The deploy branch isn't checked out (another branch, a detached HEAD), in the tree or a submodule | Fail: someone ran git by hand on the server. | admin |
| E4  | A file the file owner can't read | Fail, naming it: gitofish can't record it. | admin |
| E5  | A stale `index.lock` or other git lock | Removed with a warning (Q29), at the start of SYNC and DEPLOY. | (healed) |
| E6  | A git repo made in the tree (§6.2) | Fail, naming the directory: it would hide its contents. | admin |
| E19 | The git dir's config, `info/exclude` or `info/attributes` holds what gitofish didn't write (§6.2) | Fail. | admin |
| E7  | Committing fails (disk full, quota, permissions on the git dir) | Fail. A commit libgit2 didn't finish leaves at most a git lock (E5) and loose objects, which are harmless. | admin |
| E8  | The push to the bare repo fails (the remote wrapper, gitolite, a corrupt bare repo, a submodule's repo missing in gitolite) | Fail. The commit stays in the tree, and the next SYNC pushes it (the tree is ahead). Submodules pushed already hold the true state. | admin |
| E20 | A crash after the commit, before the push | The next SYNC pushes it. | (healed) |
| E21 | SYNC fails in PRE_GIT | The operation stops, POST_GIT doesn't run: PRE_GIT releases the lock itself (done). | as the cause |

### git serves the fetch or receives the push

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E22 | gitolite denies the access, or the push isn't a fast-forward (H5) | git's own message. POST_GIT runs, SYNC is a no-op, the lock is released. | refusal |
| E23 | The developer disconnects or presses Ctrl-C | Verified (V1, §91.4): no signal reaches gitofish, whatever runs goes on to the end, only its writes to stderr fail. A PRE_GIT that waits for the lock keeps waiting, then SYNCs. Then git fails, and gitolite-shell exits **without running POST_GIT** (it does so whenever git exits non-zero): the lock goes stale (E18). | (healed) |

### The deploy step (`reference-transaction`, state `prepared`)

Before the deploy record is written, a failure leaves the tree untouched, and the push fails with
the reason:

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E14 | `sudo` or the binary fails, as in PRE_GIT | The hook fails, git aborts the update. | admin |
| E24 | The transaction doesn't hold the lock (it lost it as stale, E18) | Refused, untouched. | admin |
| E25 | The hook's input is unexpected, or deletes the deploy branch | Refused, untouched (done). | refusal |
| E26 | The repo is claimed for another place (Q65) | Refused, naming the place (done). | refusal |
| E3  | The tree's deploy branch isn't at `old` | Refused (done): run a fetch to sync it first. | admin |
| E27 | Files changed on the server since PRE_GIT's SYNC | Committed, and the push is refused (done): fetch, merge and push again. POST_GIT pushes the commit. | refusal |
| E10 | Fetching `new` fails: a submodule commit the developer didn't push, the transport | Refused, untouched. | refusal |
| E28 | `new` has submodules in a tree owned by root, or isn't a fast-forward of `old` | Refused, untouched (done). | refusal |

From here on the tree changes. The deploy record is written first (§6.3). Then any error in the
checkout (E12), the submodules (E10, E11, a claim), CREATE, `GTF_REMOVE_DOT_GIT`, FIX-PERMISSIONS
(an invalid `.gitofish.yml`, a missing path, a mode it can't set), the validators (§7.7), the checks
(§8.3), or the commit of step 5:

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E12 | Any of the above, after the first deploy | Restore `old` (done), remove the record, fail the push with the reason and "the tree is restored to `old`". | as the cause |
| E29 | Any of the above, on the first push (no `old`) | The files are left as they are, but **the tree's deploy branch is removed**, so the tree counts as fresh again, and SYNC finds nothing to sync in a tree whose deploy branch has no commit. Before, the branch stayed, and the next SYNC found the tree ahead of the empty bare repo and pushed the failed commit: the push that failed landed after all. (The adoption, §7.6, is the one SYNC that makes the first commit of a branch.) | as the cause |
| E30 | The restore fails too | The record stays, and says so. The push fails with both reasons. Every following operation tries the restore again first (§6.3), and fails until one succeeds. | admin |
| E31 | The hook is killed or the server crashes, at any point after the record | The next operation finishes it (§6.3). | (healed) |
| E32 | The developer presses Ctrl-C during the deploy | Verified (V1): the deploy goes on and **the push lands**, though the developer never sees it succeed; their next fetch shows it. POST_GIT doesn't run (E23), which is why the actions move to the `committed` state (E40). Whatever writes to stderr after the disconnect (the actions' output, the waiting message) ignores a failed write (F5); Rust's `eprintln!` panicked on it. | (healed) |

### git updates the ref

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E33 | git fails to move the ref after the hook said yes (disk full, a ref lock) | Verified (V2): the push fails with `failed to update ref`, and git does **not** run the hook with `aborted`. The tree stays at `new`, the bare repo at `old`, and POST_GIT's SYNC (POST_GIT does run here), or the next one, pushed `new`: **the push that failed landed.** RECOVER (§6.3), at the start of POST_GIT and of every later operation, restores `old`. | as E12 |
| E39 | git leaves a stale `refs/heads/<branch>.lock` in the bare repo (seen in V2) | Every push of SYNC to that repo fails (E8) until an admin removes it: it is the hosting user's file, which the file owner can't touch. The message names the file. | admin |

### The hook's `committed` state

The ref has moved: the deploy is final. Unlike POST_GIT, git runs this state even when the client is
gone (V1), still under the lock.

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E40 | (none: where the actions run) | The actions of §8.3 run here, not in POST_GIT, which a Ctrl-C skips (E23). Then the deploy record is removed. | |
| E36 | An action fails | Reported, the others still run, the deploy stays (done, §8.3). | refusal |
| E37 | This state never runs or doesn't finish (a crash) | The next operation finds the record `deployed` with the bare repo at `new` (§6.3): it reports the actions that never ran, and doesn't run them, as §8.3 never runs an action twice and an action should not run in someone else's session. | admin |

### The POST_GIT trigger

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E34 | The deploy record is still there: the ref update failed (E33) | RECOVER first (§6.3): the bare repo is at `old`, so `old` is restored. Then SYNC. | (healed) |
| E35 | SYNC fails after a successful push | The push has succeeded already (git has told the client): the developer is told that the deploy is live but the sync failed. A server commit of DEPLOY step 5 stays in the tree; the next SYNC pushes it (E8). | admin |
| E38 | Releasing the lock fails | It goes stale once gitolite-shell exits, and is taken over (E18). | (healed) |

## 6.2 Hardening git in the tree  [done, Q67]

The git dir sits on the server and could be tampered with. gitofish therefore MUST NOT trust
any setting stored there that can hide changes or run code. The list below was first written
for the git command line; this is what it means with libgit2, measured in the L2 tests
(`tests/hardening.rs`):

- **Not an issue with libgit2:** system and global config (none is read,
  `isolate_from_git_config`), hooks (libgit2 runs none), `core.fsmonitor` and the untracked
  cache (libgit2 has neither), the author identity (always passed explicitly).
- **A changed file whose mtime was put back** (same size) is noticed: libgit2 also compares
  the ctime, which can't be set. No rehashing needed (Q32 answered: no).
- **The git dir's config holds only what gitofish writes** (CREATE, submodules), checked every
  time a repo of the tree is opened: `core.bare = false`, `core.repositoryformatversion = 0`,
  `core.filemode = true` (Q63), `core.logallrefupdates = true`, `core.worktree` (the tree, for
  the superproject), `remote.gitolite.url` and `branch.<b>.remote`/`merge` as CREATE sets them,
  `remote.gitolite.fetch` as libgit2 sets it, and `submodule.<name>.url` to a gitolite repo.
  **Anything else fails the operation** (P6): `core.excludesFile`, `include.path`,
  `core.autocrlf`, `filter.*`, `core.ignoreCase`, … An allowlist, not a list of known
  dangers: a setting nobody thought of is refused too.
- **`info/exclude` and `info/attributes`**, which config can't disable: comments only (libgit2's
  template of `info/exclude` is comments). Rules fail the operation.
- **The assume-unchanged and skip-worktree bits** are cleared in every index before looking for
  changes, with a warning in the log: libgit2 honours them, and a file marked that way changed
  unnoticed in the tests. gitofish never sets them.
- **A git repo made in the tree** (E6): libgit2 lists it as an untracked directory, and adding
  it would record only a gitlink. SYNC fails, naming the directory.

`.gitignore` files in the tree are themselves tracked, so any change to them is a server
change that the developer sees.


## 6.3 The deploy record  [agreed, as built]

A deploy changes the tree before git moves the ref (P8). Between the two, a crash or a failed ref
update leaves the tree at `new` and the bare repo at `old`, and the next SYNC would push `new`: a
push the developer saw fail would land, half checked out, as a `SECURITY` commit. The deploy record
makes the deploy finish or undo across a crash (F2).

**The file:** `<git_dirs>/<repo>.deploy`, next to the lock, private to the file owner. One line:
`<old> <new> <state>`, with `old` zero when the tree was fresh (the first push). It replaces
`<lock>.actions` of §8.3: the actions are planned again from `old` and `new`. One operation holds
the lock at a time, and RECOVER clears a record left by an earlier one, so no transaction id is
needed: the `committed` state checks that the record's `new` is the commit that landed. It is written to a
new file that is synced and renamed over the old one, so a crash leaves either the old contents
or the new.

**Its states:**
1. `deploying`: written by the deploy step before the first change to the tree, after the checks
   that change nothing (§6.1). If it can't be written, the push fails, untouched.
2. `deployed`: the deploy step succeeded. Written just before the hook's `prepared` state exits 0;
   if this fails, the deploy fails and is restored. The `committed` state runs the actions (§8.3),
   then removes the record.
3. `restore-failed`: the deploy failed and so did the restore (E30).

The deploy step removes the record itself when it fails and the restore works.

**RECOVER(repo)** runs under the lock, before anything else: right after LOCK in every operation
(PRE_GIT, the apt hooks, `gitofish commit`, `gitofish watch`, the adoption), and in POST_GIT before its
SYNC. Not in the hook's `aborted` state: git doesn't run it when the ref update fails (V2). With no
record, it does nothing. Otherwise it reads the bare repo's real deploy branch (as SYNC step 3) and
compares it with the record:
- **At `new`: the deploy landed,** but the `committed` state didn't run or didn't finish. The record is
  removed, and the actions that never ran are reported to the admin, not run (E37).
- **At `old`: the deploy didn't land.** Restore `old` as a failed deploy does. When the tree was fresh
  (`old` zero), whatever the bare repo has: remove the tree's deploy branch and leave the files (E29).
  Then remove the record, with a warning in the journal.
- **Anywhere else:** impossible under the lock: someone changed the bare repo by hand. Fail (admin),
  and keep the record.
- **The restore fails:** the state becomes `restore-failed` and the operation fails (E30, admin).
  The next operation tries again.

SYNC refuses to run while there is a record: RECOVER always comes first. An admin who repairs a tree
by hand removes the record, after which operations go on as usual (the book's errors page says how).

## 6.4 Time limits  [agreed, as built]

**Waiting for the lock** has a limit: `lock_timeout` in the server configuration, in seconds, set by
the installer key of the same name; the default is 600 (10 minutes). Then the operation fails with
the holder and how long it has held the lock: `<lock file> is busy: transaction <pid> has held it for
12 minutes, giving up after 10 minutes`.
- PRE_GIT fails the fetch or push.
- The apt hooks give up and say so; apt goes on (§7.8), and the next SYNC records the changes.
- `gitofish commit` (the installer's) fails, and with it the installer.
- The timer doesn't wait at all (§9.2), but tells the admin about a lock held longer than the limit
  (§6.5).

**Each program gitofish runs** has a limit, through one function (`run_command`): the actions (60 s), the
notification command (30 s), the validators `visudo --check` and `sshd -t` (60 s), and `dpkg-query`
in the apt hooks (60 s).

**Each connection to gitolite** (fetch, push, and reading the bare repo's branch, through the remote
wrapper) fails after 120 seconds without any data, and the wrapper is killed. A limit on silence, not
on the whole transfer: a large first fetch may take long.

The deploy step itself has no limit: each of its steps has one.

## 6.5 Telling the admin  [agreed, as built]

As in §9.3, only `gitofish watch` sends notifications: an operation never waits on one.
- **An operation that fails with an admin failure** (F6) writes the message to
  `<git_dirs>/<repo>.failed`; the journal has the time and the operation. The next operation on the
  repo that succeeds removes it. Which failures: those of LOCK (the time limit), RECOVER and SYNC, in
  PRE_GIT, POST_GIT, the apt hooks and `gitofish commit`, and a deploy whose restore failed (E30). A
  deploy refused for anything else is the developer's (F6), and so is its message.
- **`gitofish watch` notifies,** besides the `SECURITY` commits (§9.3):
  - the failure in `.failed`, and its own (a SYNC that fails, a RECOVER that fails);
  - the actions that never ran (E37), written down by RECOVER to `<git_dirs>/<repo>.unrun`, with
    the subject `gitofish: actions of <repo> on <host> never ran`;
  - a lock held longer than `lock_timeout`: an operation that hangs.

  Subject: `gitofish: <repo> on <host> needs an admin`; the message on stdin.
- **Once per failure:** the watch remembers what it notified last, `<git_dirs>/<repo>.failure-notified`.
  The same failure isn't notified again at every run. When the failure is gone, one notification says
  so: `gitofish: <repo> on <host> works again`. A failure an operation wrote down that the watch finds
  gone already is notified once, as `gitofish: <repo> on <host> failed, and works again`.
- **Without the timer,** failures go to the journal only: the admin opted out of notifications.

## 6.6 Verified in the VM  [done]

- **V1. Ctrl-C and disconnects** (E23, E32): done, §91.4. No signal reaches gitofish; POST_GIT is
  skipped when git fails, which it does once the client is gone.
- **V2. A ref update that fails after `prepared`** (E33): done, §91.4. No `aborted`; the push that
  failed lands at the next SYNC.
- **V3. A deploy killed** (`kill -9` of the binary during a slow check, after the checkout, before git
  moves the branch; `tests/vm/etc.fish`): the push fails, and the next operation's RECOVER puts the
  previous version back and removes the record. A loop that kills it as soon as the record appears
  (tried in `push-flow.fish`) was too slow to catch a deploy. The other points of a crash are in
  `tests/recover.rs`.
- **V4, V5. Ctrl-C during a deploy with actions** (`tests/vm/etc.fish`): the push lands, the actions
  run in the `committed` state, and one whose output reaches nobody doesn't stop the next. Without a
  Ctrl-C, their output reaches the developer as before.

## 6.7 The etc module  [agreed, as built]

The steps of §7 that the fetch and push path doesn't cover: the adoption, owners in
FIX-PERMISSIONS, the validators, the apt hooks. A deploy into `/etc` is a deploy as in §6.1, with
the record of §6.3: what follows is only what differs. What the installer does around the adoption
(moving `/etc/.git`, purging etckeeper, `scrub_history`, a run that stops halfway and is run again)
is part of the installer's walk.

### The adoption (`gitofish adopt`, §7.6)

It runs under the lock, before anyone can push. Whatever stops it, the installer stops too, and
running the installer again runs `gitofish adopt` again: **it MUST give the same result as a run
that never stopped.**

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E41 | Stopped after the kept git dir's configuration was set aside (any later error, a crash) | **Was a bug:** the second run set aside the configuration again, over `config.before-gitofish`, and the original was lost. An existing `config.before-gitofish` is kept: only a configuration that isn't gitofish's is set aside (done). | admin |
| E42 | A mode no rule can express, or the generated `.gitofish.yml` doesn't reproduce the tree | Stop before committing, listing the paths (done). A `.gitofish.yml` the adoption generated is removed again, so that the next run generates it anew (done); before, it was kept as the admin's own, and failed the check again. One that was there before is left alone. (A generated file that fails its check is a bug of gitofish: the message says so.) | admin |
| E43 | The commit or the push fails, or a crash after the commit | The next run finds the branch with its commit and pushes it (SYNC, E8): no second adoption commit (tested). | admin |

### Owners and modes (§7.4, §7.5)

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E44 | `new`'s `.gitofish.yml` doesn't parse, names a user or group the server doesn't have, an owner in a content tree, or a literal path `new` doesn't track | **Checked before the record** (it only needs the commit): refused, untouched (done). Before, it failed in FIX-PERMISSIONS, after the checkout, and the tree was restored. Applies to content trees too. | refusal |
| E45 | Restoring `old` after a failed deploy, when `old`'s rules name a user or group deleted since it was deployed | **The restore failed** (E30): every operation failed until an admin recreated the user, and no push could fix it. Now a restore leaves the owner of the paths of such a rule as it is, with a warning, and sets everything else. Those paths are already owned by a number without a name: the restore changes nothing about them. The next push must fix the rule (E44). (done) | admin (warned) |
| E46 | `chown` before `chmod`: for a moment, the new group has the old mode (`0660 root:a` becoming `0600 root:b` lets `b` write) | The bits the new mode doesn't give are removed first (done), then the owner, then the mode. A crash in between leaves fewer rights, never more; RECOVER finishes it (E31). | (none) |
| E47 | SYNC finds a mode no rule can express (§7.5) | SYNC fails, naming the path (done), and so does every fetch and push, until an admin changes the mode on the server. Notified (§6.5). | admin |

### The validators (§7.7)

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E48 | A validator rejects the file, hangs (60 s, §6.4) or can't start | The deploy fails, `old` is restored (done). | refusal |
| E49 | A validator fails on something the push didn't change (a host key missing for `sshd -t`, a broken include outside the tree) | Every push fails with its output. The developer sees it and tells an admin. | refusal |
| E50 | **A crash while a broken `sshd_config` or `sudoers` is live:** between the checkout and the end of the restore, the validators' and the checks' time included | The next operation restores `old`, but after a reboot sshd reads the broken file first, and nobody can log in to run one. **Accepted, without a service at boot** (the admin's choice): the window is the length of the deploy, and the book says how to recover from the server's console: `gitofish recover`, which takes the lock, runs RECOVER and releases it (sudo works again too) (done). | admin (console) |

### The apt hooks (§7.8)

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E51 | `apt pre` fails (SYNC fails, `dpkg-query`, the lock limit) | It releases the lock, apt goes on (done). **Then `post` committed the changes made before apt under apt's name:** a change by hand passed as a package's. Now a `post` that doesn't find the lock held by its apt process commits with the `SECURITY` message, the package changes in the body (done). | as the cause |
| E52 | `apt post` fails (the commit, the push) | Reported, apt goes on (done). The commit stays and is pushed by the next SYNC (E8); a commit that wasn't made is a `SECURITY` commit then. | admin |
| E53 | `apt post` never runs: apt killed or Ctrl-C, the power, or dpkg failed | The lock goes stale and is taken over (E18); the next SYNC commits the packages' changes as `SECURITY`. Accepted: the admin ran apt and saw it fail. | (healed) |
| E54 | An apt run holds the lock a long time (a large upgrade, a prompt nobody answers) | Pushes give up after `lock_timeout` (§6.4), naming the holder; the watch notifies (§6.5). Accepted: apt is interactive, the admin running it is there. | refusal |
| E55 | A crash while the package list is written | A cut list: the next `post` would claim hundreds of installs. Written like the record (temporary file, fsync, rename) (done). | (healed) |
| E56 | `apt post` waits for the lock (`pre` failed, an operation holds it) | Up to `lock_timeout`, holding apt up. With E51, a `post` that doesn't hold the lock takes it without waiting; if it is busy, it leaves the changes to the next SYNC (`SECURITY`). A hook never holds apt up for another operation (done). | (none) |
| E57 | `dpkg -i` run by hand, or another tool that calls dpkg without apt | No hook runs: the changes are a `SECURITY` commit (as designed; the book says so). | (none) |

### Found by the VM tests

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| E58 | **Every restore removed the empty directories of the tree:** the restore's checkout removed untracked files, and git can't track an empty directory. In `/etc`: `apt/preferences.d`, `apt/sources.list.d`, after the first rejected push. In a content tree: an empty `uploads/`. | The restore removes by name what the failed deploy added: the paths `new` has and `old` doesn't (also when a crash stopped the checkout before git's index knew them), then the directories this empties that `old` doesn't have, never through a symlink. Nothing else untracked goes (done, `tests/recover.rs`). A directory that was there empty before and got a file from the failed deploy goes too: rare, and the next push brings it back if it is in the commit. | (bug) |
| E59 | **A recorded rule was appended at the end of `.gitofish.yml`,** inside `on_deploy:` when that block comes last: an `on_deploy` entry, and at the next change a duplicate key that failed every SYNC. | Appended at the end of the `permissions:` block (done). `permissions: {}`, which the adoption writes for a tree with only the defaults, takes rules too. | (bug) |
| E60 | **The apt lock was stale while dpkg ran:** apt runs each hook in a child of its own (`apt-get` under `apt-get`), which is gone after the hook. The lock named that child, so any operation could take it over during dpkg, and `post` took it over too (E51 showed it: `post` found the lock not held by its apt). | The holder is the first ancestor that isn't a shell, and above it the processes of the same program: the apt run itself (done). | (bug) |

gitofish sets the umask of a program it runs in its own process, for the moment it starts it. That is
safe in gitofish, which does one thing at a time, but not in the parallel tests: another test's checkout
created a file `0644` instead of `0600`. The test that looks at the umask has a binary of its own now
(`tests/umask.rs`). Setting it in the child only would need `unsafe` code, which gitofish avoids.

### Verified in the VM

- **V6.** E50 (`tests/vm/etc.fish`): a deploy killed with its gitolite-shell, so that no POST_GIT
  recovers it; `gitofish recover` run as root brings back `old`'s file, and run again does nothing. The
  file is not a broken `sshd_config`: a validator would refuse that before the slow check the test
  kills, and what matters is the recovery.

## 6.8 The periodic check  [agreed, as built]

The steps of §9, with §6.5. The watch is how the admin hears about failures, so its own failures
matter twice: a watch that stops checking, or that can't notify, looks exactly like a server where
nothing happens.

### The timer's script (as the hosting user)

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| W1  | `gitolite list-phy-repos` fails (gitolite's rc broken, `HOME` wrong) | **Was a bug:** the loop ran over nothing and the service succeeded: no repo was checked, and nothing said so. Now the script fails (done). | admin |
| W2  | `gitolite git-config` fails for a repo | The error was thrown away and the repo counted as one without a tree: silently not checked. Now status 1 is "not set" (gitolite's `git-config` exits 1 when it finds nothing), any other status a failure (its fatal errors are Perl's `die`: errno or 255), and the repo counts as failed (done). | admin |
| W3  | `sudo` or the binary fails for a repo | The repo counts as failed, the others are checked, the service fails and the journal names them (done). | admin |
| W4  | `gitofish watch` hangs for a repo (a tree on a dead network mount, a step without a limit) | The service never ended, and **the timer never started another run**: the periodic check stopped for every repo, silently (`OnUnitInactiveSec` counts from the end of the last run). Now each repo has a limit in the script (`timeout`, 10 minutes; sudo passes the `TERM` on, a `KILL` 10 seconds later reaches sudo only); the repo counts as failed, and the next repo is checked. Its lock goes stale (E18) (done). | admin |

### `gitofish watch` (as the file owner)

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| W5  | An error before SYNC: the lock file can't be opened or read, `/proc` hides the holder (E16, E17) | It ended the watch before the code that writes down and notifies failures: the journal and the service only. Now every error of the watch goes through §6.5, notified once like a SYNC error (done). | admin |
| W6  | An operation holds the lock | Skipped (done); held longer than `lock_timeout`: notified (done, §6.5). | (none) / admin |
| W7  | RECOVER or SYNC fails | Written down and notified once (done). **The `SECURITY` commits were not notified then:** after a failed SYNC the watch stopped before it looked for new commits. A push that failed (E8) after the watch committed a change found on the server left that change unnotified until the push worked. Now the new commits are notified whatever SYNC did (done). | admin |
| W8  | The notify command fails or times out (network down, an expired token) | The commits are notified again at the next run, the failures too (done): at least once. Each run whose notification fails also writes the warning per commit to the journal, as without `notify`, so journal monitoring sees the changes (done). | admin |
| W9  | A crash while `.notified` or `.failure-notified` is written | An empty `.notified` (created, never written) failed every later run ("not a commit id"): the watch stopped for that repo for good. (A cut one is a prefix of a commit id, which parses, and is handled as a commit gone from the history.) Now written like the deploy record (temporary file, fsync, rename), as are the failure files, and a `.notified` that doesn't hold a commit id is started anew from the deploy commit, with a warning (done). | (healed) |
| W10 | A crash after the notification, before `.notified` moves | The commits are notified again: at least once, never lost. | (none) |
| W11 | A failure whose message changes at every run (a duration, a commit id in it) | Notified again at every run: "the same failure" is the same text. The messages of §6.1 are stable; one that isn't is a bug to fix in its message. | (none) |

### When the watch itself doesn't run

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| W12 | The watch can't notify at all: the script fails before gitofish runs (W1–W4), the timer is stopped or disabled, systemd doesn't run it | Only gitofish can run the notify command, and it reads it from the server configuration, which the hosting user can't read. Nothing on the server can tell the admin through a channel that is broken. **Accepted: the periodic check is best effort.** Such a run fails, and so does its service; the book says to look for it with `systemctl --failed`. No more layers (the admin's choice). | admin |

### Decisions

- **A. W4:** a limit per repo in the script, 10 minutes (agreed).
- **B. W12:** best effort, one sentence in the book (agreed).

## 6.9 The installer  [agreed, as built]

The installer runs from the admin's machine over ssh (§3.1); its server side runs as root, step after
step (§3.3). All refusals come before the first change (§3.6). What is left is a run that stops after
it changed something: a failed command (a package mirror down, the clone of gitolite), a dropped ssh
connection, a crash.

### A run that stops halfway

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| I1  | **A first install stops halfway** | The record is written only at the end. The next run finds "signs of gitofish" without a record and stops; and each step refuses what the last run created ("user 'gitcontent' exists already"). **The server can't be installed any more** without removing every user, group, directory and file by hand, and the installer doesn't say which. | admin |
| I2  | **Adding a module stops halfway** (the etc module after `/etc/.git` was moved or etckeeper purged) | The same: the record has no etc module, and its steps refuse what exists ("/var/lib/gitofish-etc exists already"). Undoing isn't possible: etckeeper is purged. | admin |
| I3  | **An upgrade stops halfway** | Some files are new, some old, the record is the old one; the maintenance file is removed (§3.6, when the server side ends with an error). Operations run on the mix until the next run rewrites everything. | admin |
| I4  | An upgrade stops after rewriting files, before the record | **The next run refuses:** the rewritten files differ from the old record's hashes, "changed by hand". | admin |
| I5  | The ssh connection drops (a laptop's lid, a network) | The server side gets `SIGHUP` and stops wherever it is: I1–I4. During an upgrade, the maintenance file stays, and **every push is refused** ("try again in a minute") until the next run, or a reboot. The stage directory (the configuration, with a notify token) stays in the ssh user's `mktemp` directory. | admin |

**A run that stopped is finished by running the installer again** (forward, never undone:
I2 can't be undone).

- **The record is written at the start too,** before the first change: `state: installing`, the
  configuration, the modules being added. At the end of a run that succeeded, `state: installed`.
- **What the run creates is written down as it is created**, in the record: the users, the groups,
  the directories and the files the steps refuse to overwrite.
- **A run that finds `state: installing`** compares the configuration with it like an upgrade (the
  fixed keys must match), then runs the same steps again. A step that finds something it would create
  accepts it when the record says this install created it (and sets its owner and mode again), and
  refuses it otherwise, as now. The steps that can run twice already do (packages, `gitofish adopt`,
  §6.7 E41–E43; `scrub_history`, with `filter-branch --force`).
- **I4:** the hash of each file goes into the record as soon as it is written (by `put`): a run
  that stops leaves the record with the hashes of what it wrote, and the next run doesn't take them
  for files changed by hand. (A crash between a file's rename and the record's leaves one file
  "changed by hand": the message says to remove it.)
- **I5:** nothing more: the next run finishes what the dropped one started, and removes the
  maintenance file. The server side removes the stage directory itself when it ends, also on an error.

### The rest

| #   | Failure | Handling | Class |
|-----|---------|----------|-------|
| I6  | The POST_COMPILE trigger can't point HEAD at the branch, or the file owner can't join the runtime group | Never fails, by design: gitolite would skip the triggers after it, the update of the ssh keys among them. The admin who pushed `gitolite-admin` sees why; the repo's first push then fails, closed (done; the book's troubleshooting says what to do). | admin |
| I7  | `join-runtime-group` refuses (a group not allowed, denied, missing) or `usermod` fails | Refused, told and logged (done). | admin |
| I8  | The installer's commit of its changes to `/etc` fails | A warning, not a failed install; the next operation records them as `SECURITY` (done, §3.6). | (healed) |
| I9  | The pinned gitolite tag doesn't resolve to the pinned commit | Stop before changing anything (done). | admin |

### As built

- The record (`/etc/gitofish/installed.yml`) of a run in progress: `state: installing`, `base` (an
  install existed before the run), `adding` (the modules it adds), the configuration, `created`
  (`user …`, `group …`, `dir …`, each written before it is created) and `files`. `/etc/gitofish` is
  created first, at the start, for it. A run that succeeds writes `state: installed`, without
  `created`.
- `config.py` reads a record in progress: the plan says "finish the run that stopped"; the keys of a
  module being added can't change (what was created was made with them), except its admins and repos,
  which are the configuration's until the module is installed; a module being added can't be left out.
- The steps accept what the record says this install created: users (`useradd` skipped; the file
  owner's groups set with `usermod`), groups, directories, the gitolite clone (cloned again), files
  of the record (the sudoers files), the gitfile `/etc/.git` that points to the etc git dir; the keydir
  of gitolite-admin is committed only when it changed.
- The server side removes the stage when it ends, however it ends.
- Tested in `tests/vm/reinstall.fish`: a first install stopped by a sudoers file that isn't
  gitofish's, then finished; the etc module stopped in `gitofish adopt` by a mode no rule can express,
  then finished; an upgrade stopped after it wrote a new binary (an immutable server configuration),
  then finished without "changed by hand".

### Decisions

- **A. I1–I5:** finish a stopped run by running the installer again (agreed), and I4 (agreed).
## Still to walk

Nothing: every part is agreed and built.
