# 2. Push flow: the happy path  [agreed, as built]

This section covers only what happens when every step succeeds. Failures and hardening are
in `06-failures-and-hardening.md` (deferred).

## 2.1 Principles

- **P1. One branch, one tree.** A gitolite repo is managed by gitofish if, and only if, its
  gitolite options name a work tree (`GTF_TREE`). Each managed repo deploys exactly one
  branch, the *deploy branch*, to exactly one work tree.
  - The deploy branch is set per repo with the gitolite option `GTF_BRANCH`. Without it,
    the instance's default branch applies: `branch` in the installer configuration, itself
    defaulting to `deploy` (Q66). That keeps it apart from `main`, which people may already
    use for something else. The fish hooks already documented this default. Elsewhere in this spec, `deploy`
    stands for the configured deploy branch. Multiple deploy targets are multiple repos, which
  the developer can add as multiple remotes.
  - Other branches MAY exist in the bare repo, subject to the rules in `gitolite.conf`. They
    are never deployed and never synced.
- **P2. What counts as a change.** A server change is anything that `git add --all` followed
  by `git commit` would record, in the tree or in any submodule.
- **P3. The deployed files are the truth.** Whenever the tree holds commits that the bare
  repo's `deploy` lacks (a server commit), gitofish force-pushes the tree's `deploy` over the
  bare repo. Any developer commits that diverge from it are dropped from the bare repo.
  When the tree has nothing new, nothing is pushed.
  - For the **superproject**, the bare repo can never be ahead of the tree. A push to `deploy`
    is deployed *before* the ref is updated, and the push fails if the deploy fails (P8).
  - For **submodules**, being ahead is the normal workflow: the developer pushes the
    submodule repo before the superproject. The superproject's pointer records exactly what
    is deployed.
  - A **diverged** submodule is force-pushed too (Q62), even when that drops submodule commits
    the developer pushed but hasn't deployed yet: the developer has them locally, and other
    branches remain for keeping work on the server.
- **P8. Deploy or reject.** A push to `deploy` is deployed after gitolite has authorised it,
  but before `deploy` is updated in the bare repo. If the deploy fails, gitofish restores the
  tree to `old`, `deploy` stays where it was, and the developer's `git push` fails with the
  error.
- **P4. Only fast-forwards from developers.** A developer can only advance `deploy` by a
  fast-forward that contains every server commit. Gitolite enforces this: the developer has
  no rewind right on `deploy`.
- **P5. Least privilege.** Every user gets the smallest set of rights that makes the flow
  work.
- **P6. Fail closed.** If gitofish cannot establish P3, the triggering fetch or push fails.
- **P7. Serialised.** Operations on one repo never run concurrently. A second operation
  waits until the first one is done.

## 2.2 Building blocks

Each scenario in §2.3 is made of these procedures. "Each repo, deepest first" means:
every submodule, recursively, children before parents, then the superproject.

**LOCK(repo).** Take the exclusive per-repo lock, waiting if it is held. It is released
when the triggering gitolite operation ends.

**SYNC(repo).** Makes P3 true before a developer operation.
1. If the tree does not exist yet, or its deploy branch has no commit yet (a first push that
   failed, §6.1 E29), there is nothing to sync. This is the state before the first push to
   `deploy`.

   **Owners, groups and modes in a content tree,** before the commit, on the paths the next commit
   tracks (and the directories that hold them):
   - **A mode changed on the server is recorded,** as in a root tree (§7.5, all its points): an exact
     rule appended to `.gitofish.yml`, committed with the rest. Only modes: a content tree's rules
     name no owner. Compared with what the rules give (FIX-PERMISSIONS below), on the paths the file
     owner owns. A mode no rule can express fails SYNC.
   - **A group other than the runtime group fails SYNC** (P6), naming the paths: the file owner is a
     member of every site's runtime group, so a changed group can give one site's files to another
     site's runtime user, and a content tree's rules can't record it. Every fetch and push fails
     until an admin sets it back (`chgrp`).
   - **A path the file owner doesn't own is reported,** like an ignored file (step 4): those that
     weren't so at the last SYNC, to whoever's operation ran it and the journal, `gitofish: <repo>:
     tracked files the file owner doesn't own:` with each path and its owner;
     `<git_dirs>/<repo>.owners` holds the list, and the watch notifies it (§9.3). Not a failure: a
     file the runtime user wrote, which SYNC committed, is legitimately its own. Only root can give
     the file owner's files to someone else.
2. In each repo, deepest first, if anything is to be committed:
   - run `git add --all`;
   - run `git commit` with the configured author and the message
     `SECURITY: New/Modified files appeared on server`. The commit itself lists the files.
3. In each repo, deepest first: compare the tree's `deploy` with the bare repo's `deploy`:
   - *equal*, or *behind* (the bare repo contains the tree's `deploy`): push nothing;
   - *ahead* (the tree contains the bare repo's `deploy`): `git push gitolite deploy:deploy`;
   - *diverged*: `git push --force gitolite deploy:deploy`.

   The comparison MUST use the bare repo's real current `deploy`, either by fetching first
   or with `ls-remote`, not a possibly stale remote-tracking ref.
4. **Ignored files** (content module only): list the files in the tree that `.gitignore` hides from
   git, in every repo of the tree, inside ignored directories too. Those that weren't there at the
   last SYNC are reported: a warning to whoever's operation ran it (the developer's terminal on a
   fetch or push) and to the journal, `gitofish: <repo>: ignored files appeared in the tree, not
   recorded by git:` and the paths (at most 50, then a count). They are not committed and nothing
   is refused: someone may have put a file where git doesn't look. `<git_dirs>/<repo>.ignored` holds
   the list of the last SYNC; without it, every ignored file is new. A file that `ignored_quiet` in
   `.gitofish.yml` matches is never reported. A failure of this step is a warning in the journal: it
   never fails the operation.

   Not in the etc module: only root writes to `/etc`, and whoever can is root already (§7.1); its
   `.gitignore` lists files that appear on their own (`*.dpkg-old`, `lvm/archive/`).

**CREATE(repo, new).** Runs on the first push to `deploy`, in the deploy step.
1. The tree directory MUST NOT exist, or MUST be an empty directory. An empty directory keeps
   its owner and modes, so admins can pre-create the web root.
2. The bare repo has no refs yet at this point, so it cannot be cloned (X-3). Instead:
   - initialise the git dir `<GTF_GITDIR>` with the tree as its work tree (libgit2:
     `init_opts` with `workdir_path` and `no_dotgit_dir`, X-13);
   - add the remote `gitolite` with the URL `gitofish://gitolite/<repo>` (§2.4);
   - `branch.deploy.remote = gitolite` and `branch.deploy.merge = refs/heads/deploy`, so
     that relative submodule URLs resolve against gitolite (X-4).

   DEPLOY then fetches `new` and checks it out. Submodules are initialised from it, and
   their remotes are named `gitolite` as well. Their URLs resolve to
   `gitofish://gitolite/<submodule repo>` (X-16).
3. If `GTF_REMOVE_DOT_GIT` is set, delete the `.git` gitfile in the tree and in every
   submodule, after every DEPLOY (newly added submodules included) and after a restore. Only a
   file is deleted: a `.git` directory fails the deploy (P6). gitofish never needs the gitfiles:
   it opens every repo through its git dir, and walks the submodules itself. When it commits, it
   records each submodule at its HEAD read from the submodule's git dir, because libgit2's
   `add_all` only sees a submodule's HEAD through its gitfile (found in the L2 tests).
4. Run FIX-PERMISSIONS.

**DEPLOY(repo, new).** Runs when a developer's push to `deploy` has been authorised by
gitolite, but before `deploy` is updated in the bare repo (P8; the mechanism is in §2.4).
0. Check that the tree's `deploy` is at `old`; anything else fails the push (P6). Then run SYNC
   step 2, in every repo of the tree: the runtime user is not held by the lock, so files may have changed since PRE_GIT's
   SYNC. If a server commit is made, **fail the push**, as in H5: POST_GIT's SYNC pushes the server
   commit, and the developer fetches and merges it. Deploying over the changes would lose them.
1. In the tree: `git fetch gitolite <new>`, then fast-forward `deploy` to `new`. Every step of
   DEPLOY names the commit by its **hash** (`new`, `old`), never by a branch name of the bare
   repo. During DEPLOY, the bare repo's `deploy` still points to `old`. This is a fast-forward by construction, because SYNC ran under the same lock.
2. Update **all** submodules, recursively, to exactly the commits that the superproject
   records. Initialise submodules that were newly added. For submodules that were removed,
   delete their files from the tree and their git dirs.
   - A submodule's git dir is `<parent git dir>/modules/<name>`. gitofish opens it there, with the
     work tree set explicitly, never through the `.git` gitfile in the tree (which
     `GTF_REMOVE_DOT_GIT` deletes).
   - A new submodule is created like CREATE, not cloned: init its git dir, add the remote
     `gitolite`, **fetch the recorded commit by hash** and check it out. The commit need not be on
     any branch of the submodule's repo.
   - **The submodule URL must resolve to `gitofish://gitolite/<repo>`** (a relative URL like
     `../css`). Anything else in `.gitmodules` (a path on the server, another host) fails the
     deploy: the file owner only ever fetches through gitolite.
   - Submodule names and paths must be relative paths without `..`: gitofish creates and deletes
     directories by them.
   - **A repo is checked out in one place only** (Q65): as the superproject of one tree, or as one
     submodule of one tree. Two checkouts would both push their server commits to the same
     `deploy`, and force-push over each other's (P3). A site that needs the same code twice uses
     two repos. gitofish enforces it with a **claim** per repo,
     `<git_dirs>/claims/<repo>`, holding where it is checked out (`website`, `website/css`):
     - DEPLOY claims the superproject and each submodule before checking it out; a repo claimed
       for another place fails the deploy, with a message naming that place. Claims are
       created with `O_EXCL`, so two deploys can't both claim the same repo.
     - Removing a submodule releases its claim. A claim stays when a tree is abandoned: the
       admin deletes the claim file to move a repo elsewhere.
3. In each submodule, point `deploy` at the checked-out commit and check `deploy` out. Earlier
   (older) commits are allowed; see Q4 in the "Answered" list.
4. Run FIX-PERMISSIONS.
5. Run SYNC step 2. Not step 3: the push can't happen here, because the transaction this runs in
   holds the bare repo's `deploy` (it is locked until the hook returns). POST_GIT's SYNC pushes a
   commit made here, under the same lock, so that P3 holds after the operation.

**From the first change to the tree on (step 1's checkout), any error restores the tree and
its submodules to `old`** and fails the push (P8, X-15). The restore uses step 2 with `old`:
submodules the failed deploy added are removed, those it removed come back from gitolite. On the first push there is no `old`:
the failed tree's files are left as they are, its deploy branch is removed, and the push fails.
Before the first change, the deploy writes the **deploy record** (§6.3), so that a crash or a ref
update that fails afterwards is finished or undone by the next operation.

**FIX-PERMISSIONS(repo, commit).** Sets the modes that git does not carry from the developer's
machine to the server (Q64). The developer declares them in `.gitofish.yml` at the root of the
superproject; gitofish applies them itself, **as the file owner, without root**: every file
belongs to the file owner and the runtime group (T3), so changing modes needs no other rights.
The file is data that gitofish parses, never code that it runs. In a tree owned by root (the etc
module), rules also name owners, and the defaults differ (§7.4).

```yaml
# .gitofish.yml
permissions:
  uploads    : 2770   # the runtime group may write here
  config.php : 0600   # not even the runtime group may read it
  "**/*.sh"  : 0750   # a key with * must be quoted: YAML reserves it
```

- **`ignored_quiet`:** a list of paths or patterns, as the keys of `permissions`, of ignored files
  that are expected to come and go, such as a cache directory in the tree: SYNC never reports them
  (step 4). A path without `*` or `?` need not exist.

  ```yaml
  ignored_quiet: [ "wp-content/cache/**" ]
  ```

- **Read from the commit**, not from the tree: the file of `new` after a deploy, of `old` after
  the restore. The runtime user may write to parts of the tree, and must not be able to change
  the rules. No file, or no `permissions` key: only the defaults apply.
- **Unknown keys are an error,** as in the server configuration: a typo must not be ignored.
  The file is reserved for gitofish's per-repo settings.
- **Keys are paths or patterns,** relative to the root of the tree, with `/` between
  directories, never absolute and never with `..`. They may reach into submodules; a
  submodule's own `.gitofish.yml` is ignored. Patterns: `*` and `?` match within one path
  component, `**` matches any number of components, including none.
  - A key without `*` or `?` names one path, which **must exist** and must not be a symlink:
    a typo fails the deploy instead of being ignored.
  - A pattern may match nothing.
- **Modes are octal digits,** quoted or not: `2770`, `0640`, `"0640"`. gitofish reads the
  digits as written. YAML's own number notations (`0o640`, `0x1a0`, `0b111`) are refused: their
  digits would be a different mode. (Implementation: YAML reads `2770` as a number and `0640`
  as a string; a number counts only if the file has it as plain digits.)
- **Allowed bits:** read, write and execute for the owner and the group; read and execute for
  others; the setgid bit and sticky bit on directories. Never setuid, never setgid on a file,
  never write for others.
- **One rule covers files and directories.** On a directory, each read bit also gives search
  (like chmod's `X`), the owner always has `rwx` (gitofish has to walk it), and setgid is
  always set, so that new files keep the runtime group (T3). So `"**": "0640"` gives files
  `0640` and directories `2750`. On a file, setgid and sticky are dropped.
- **Every path the file owner owns gets a mode,** every time, so that removing a rule takes
  effect: the mode of the **last** rule that matches it, otherwise the default:
  - directories `2750`;
  - files `0640`, or `0750` when the owner's execute bit is set (git's executable bit).

  Paths owned by another user, like files the runtime user uploaded, are left alone: the file
  owner cannot change them, and they are the runtime user's.
- **Every path the file owner owns gets the runtime group,** every time: a group changed on the
  server is set back. Before the group changes, the bits the new mode doesn't give are removed, as for
  owners in a root tree (§6.7 E46).
- The walk covers the whole tree, tracked or not, submodules included. It skips `.git`
  entries and **never follows symlinks**: every path is opened relative to its parent
  directory with `O_NOFOLLOW` and changed through that handle (`fchmod`), so that the runtime
  user cannot redirect a change by swapping a path for a symlink during the walk. Only
  regular files and directories are changed.
- A rule that sets the execute bit differently from what the developer committed makes a
  server commit (Q63): the developer merges it once, and the two then agree.
- It runs after every change to the tree: after DEPLOY's steps 1–3 (and CREATE), and after
  the restore of `old`. Any error (invalid file, missing path, a mode it can't set) fails the
  deploy: the tree is restored to `old`, with `old`'s permissions.

## 2.3 Scenarios

Each scenario lists the triggers in order:
- the PRE_GIT trigger runs before git starts;
- the *deploy step* (§2.4) runs after gitolite has authorised a push, before the ref update;
- the POST_GIT trigger runs after git has finished: SYNC, then UNLOCK. Its SYNC is a no-op
  unless something changed during the operation or DEPLOY committed (DEPLOY step 5). It is not
  repeated in each scenario below.

**H1. First push of a new repo.**
1. The admin adds the repo with its `GTF_*` options to `gitolite.conf` and pushes
   `gitolite-admin`.
2. The developer runs `git push <remote> deploy`.
3. PRE_GIT: LOCK, then SYNC (nothing to do: no tree yet).
4. gitolite authorises the push. Deploy step (§2.4): CREATE from `new`, then DEPLOY
   (DEPLOY steps 1–3 are no-ops right after the clone).
5. git updates `deploy`. Result: the tree contains `deploy`, and the bare repo's `deploy` equals the
   tree.

**H2. Fetch, server unchanged.** PRE_GIT: LOCK, SYNC (nothing to commit, so the force-push is a
no-op). git serves the fetch.

**H3. Fetch, server changed.** PRE_GIT: LOCK, SYNC (a server commit is made and pushed). The
developer fetches the server commit and sees exactly what changed.

**H4. Push to `deploy`, server unchanged, fast-forward.** PRE_GIT: LOCK, SYNC (no-op).
gitolite authorises. Deploy step: DEPLOY. git updates `deploy`. The developer sees a success
message.

**H5. Push to `deploy`, server changed.**
1. PRE_GIT: LOCK, SYNC (a server commit is made and pushed).
2. The developer's push is no longer a fast-forward. Gitolite rejects it, and the developer
   sees git's non-fast-forward error.
3. The developer fetches (H3), inspects and merges locally, then pushes again (H4).

**H6. Push to `deploy` that bumps a submodule pointer.**
1. The developer pushes the submodule repo. It has no `GTF_TREE`, so gitofish does nothing,
   and the submodule's `deploy` in gitolite is now ahead of the deployed commit.
2. The developer pushes the superproject. SYNC: the submodule tree is clean and behind its
   bare repo, so nothing is pushed (SYNC 3).
3. DEPLOY moves the submodule to the new commit. This commit is reachable in the
   submodule's bare repo, because the developer pushed it in step 1.

**H7. Push to a branch other than `deploy`.** PRE_GIT: LOCK, SYNC (yes, also here, so that the
developer's view of `deploy` is never stale). git accepts if `gitolite.conf` allows it. Nothing
is deployed.

**H8. A push to the `gitolite-admin` repo, or to a repo without `GTF_TREE`.** gitofish does
nothing.

**H9. Two developers operate on the same repo at the same time.** The second waits at LOCK
until the first operation has finished completely, including DEPLOY.

## 2.4 Technical notes

- **Where the deploy step runs (P8):** in a git **`reference-transaction` hook**, in its
  `prepared` state (git ≥ 2.28). It is installed for every repo through gitolite's common
  hooks.
  - At that point, gitolite's `update` hook (access check, rewind check, VREFs) has already
    passed, the received objects have left quarantine and sit in the bare repo's object
    store, and `deploy` is locked but not yet moved. If the hook exits non-zero, git aborts the
    ref update, and the developer's `git push` exits non-zero.
  - In the `committed` state, after the ref moved, the hook runs the deploy's actions (§8.3) and
    removes the deploy record (§6.3). It ignores the `aborted` state, which git doesn't run when the
    ref update fails (§91.4), and transactions caused by the file owner's own pushes (loop
    avoidance).
  - **Why not update first and roll back:** once a ref is updated, git has already decided
    to report success to the client. No later hook (`post-receive`, `post-update`,
    `reference-transaction committed`) can change the exit status of `git push`. A rollback
    there would leave the developer with a "successful" push that is not on the server.
  - **Why not `pre-receive`:** it runs *before* gitolite's `update` hook, so it would deploy
    pushes that gitolite is about to deny.
- **Making `new` available to the tree:** the tree fetches the commit by id over the normal
  gitolite remote, as the file owner. No bundle is needed.
  - **libgit2, not the git command line (Q57).** The binary does all git work in the tree
    with libgit2. It registers its own transport for `gitofish://` URLs: the tree's remote is
    `gitofish://gitolite/<repo>`, and each connection runs the remote wrapper (§5.4), which
    runs gitolite-shell as the hosting user. libgit2 speaks protocol v0; fetching by hash
    from a bare repo without refs works over v0 (X-11), so protocol v2 is not needed.
  - The bare repo sets `uploadpack.allowAnySHA1InWant = true`, because `new` is not yet
    reachable from any ref.
  - This fetch goes through gitolite, which runs PRE_GIT for it. Loop avoidance MUST skip it,
    and it MUST NOT try to take the repo lock, which the developer's operation already holds.
  - Verified in the VM with gitolite and SSH (§91.2).
- **Prototype (2026-12-08, git 2.56.1, without gitolite, `file://` instead of SSH).** A
  `reference-transaction` hook fetched `new` by id into a separate clone, fast-forwarded it,
  and simulated a failed deploy:
  - The tree was reset to `old`, and the bare repo's `deploy` stayed at `old`.
  - The developer's `git push` exited with 128 and showed the hook's message, followed by
    `in 'prepared' phase, update aborted by the reference-transaction hook`.
  - The fetch by id also worked without `allowAnySHA1InWant` (protocol v2). We set it anyway
    and confirm both points under gitolite and SSH in the VM.
- **Quarantine:** since git 2.11, refs cannot be updated from inside `pre-receive`. Syncing
  in gitolite's PRE_GIT trigger, before `git-receive-pack` starts, avoids this.
- **Loop avoidance:** the file owner's own pushes (SYNC step 3) also pass through gitolite.
  They MUST NOT trigger gitofish. In addition, they happen while the lock is held. They are
  recognised by the fixed gitolite user of the file owner (§5.4).
- **No git configuration but the repos' own.** The binary makes libgit2 ignore the system,
  XDG and global git configuration (`/etc/gitconfig`, `~/.gitconfig`): what gitofish commits and
  checks out must not depend on settings an admin made for other purposes. The file owner has no
  home and no `.gitconfig` anyway (T8).
- **Lock span:** the lock is taken in gitolite's PRE_GIT trigger and released in its POST_GIT
  trigger. POST_GIT runs after every git operation that git finishes, including fetches and rejected
  pushes, but **not when git itself fails** (gitolite-shell then exits at once), which it does when
  the developer presses Ctrl-C (§91.4). The lock then goes stale, and the next operation takes it over.
  These are separate processes, so the lock is a lock file that records the gitolite
  transaction (`GL_TID`): `<git_dirs>/<repo>.lock`, by default `/var/lib/gitofish/<repo>.lock`
  (Q58), next to the git dir and private to the file owner. A lock whose owner process is gone is stale.
  - **Holder:** the lock file holds `<pid> <start time>`: `GL_TID`, the pid of the gitolite-shell
    process that runs the operation (it stays alive until POST_GIT has run), and that process's
    start time (`/proc/<pid>/stat`, field 22). A holder whose process is gone, or whose pid now
    belongs to a process with another start time, is stale: the next operation takes the lock over.
  - **Atomic:** the lock file is read and changed under `flock`, so two waiters can't both take it.
  - **Requires** that the file owner sees the hosting user's processes in `/proc`. With `/proc`
    mounted `hidepid=1/2`, every operation fails (its own transaction can't be found), rather than
    running without the lock.
  - **PRE_GIT** waits while another live transaction holds the lock, polling every 200 ms, and
    tells the developer once (`gitofish: waiting for another operation on '<repo>' to finish`).
    It gives up after `lock_timeout` (§6.4). Then RECOVER (§6.3). If RECOVER or SYNC fails, it
    releases the lock itself: POST_GIT won't run.
  - **The deploy step** checks that its transaction holds the lock, and refuses to deploy otherwise.
  - **POST_GIT** runs RECOVER, then SYNC, and releases the lock whatever they do. A transaction that finds the lock held by
    another one (it lost it as stale) leaves it alone.
  - Verified in the VM: a held lock makes a fetch wait and say so; of two simultaneous pushes from
    the same base, one lands and the other is rejected as not a fast-forward (`tests/vm/push-flow.fish`).
