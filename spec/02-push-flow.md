# 2. Push flow: the happy path  [draft]

This section covers only what happens when every step succeeds. Failures and hardening are
in `06-failures-and-hardening.md` (deferred).

## 2.1 Principles

- **P1. One branch, one tree.** A gitolite repo is managed by gitofish if, and only if, its
  gitolite options name a work tree (`GTF_TREE`). Each managed repo deploys exactly one
  branch, the *deploy branch*, to exactly one work tree.
  - The deploy branch is set per repo with the gitolite option `GTF_BRANCH` and defaults to
    `deploy`. That keeps it apart from `main`, which people may already use for something
    else. The fish hooks already documented this default. Elsewhere in this spec, `deploy`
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
1. If the tree does not exist yet, there is nothing to sync. This is the state before the
   first push to `deploy`.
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
3. In each submodule, point `deploy` at the checked-out commit and check `deploy` out. Earlier
   (older) commits are allowed; see Q4 in the "Answered" list.
4. Run FIX-PERMISSIONS.
5. Run SYNC step 2. Not step 3: the push can't happen here, because the transaction this runs in
   holds the bare repo's `deploy` (it is locked until the hook returns). POST_GIT's SYNC pushes a
   commit made here, under the same lock, so that P3 holds after the operation.

**From the first change to the tree on (step 1's checkout), any error restores the tree and
its submodules to `old`** and fails the push (P8, X-15). The restore uses step 2 with `old`:
submodules the failed deploy added are removed, those it removed come back from gitolite. On the first push there is no `old`:
the failed tree is left as it is, and the push fails.

**FIX-PERMISSIONS(repo).** Restores ownership and modes that git does not track:
`etckeeper init` for etc (later), otherwise the admin's script `/etc/gitofish/permissions/<repo>`
(T10), when it exists. gitofish does not know about permissions itself. The root-owned script
is responsible for all of them, including the upload directories that the runtime user may
write but must not execute.
- It runs after every change to the tree: after DEPLOY's steps 1–3 (and CREATE), and after the
  restore of `old`, so `old` gets its permissions back too.
- As root through `sudo -n`, never waiting for a password; **without arguments** and with the
  environment cleared (only a fixed `PATH`), from `/`. The sudoers rule allows exactly
  `<script> ""`.
- Its stdout and stderr go to gitofish's stderr, which reaches the developer's push output;
  never stdout, which is the git protocol stream in a gitolite trigger.
- A script that fails fails the deploy: the tree is restored to `old` (P8), and the script runs
  again for `old`.
- Without a script there is nothing to do: with T3's defaults it is often not needed.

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
  - The hook ignores the `committed` and `aborted` states, and transactions caused by the
    file owner's own pushes (loop avoidance).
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
  trigger. POST_GIT runs after every git operation, including fetches and rejected pushes.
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
    No timeout yet (§6). If its SYNC fails, it releases the lock itself: POST_GIT won't run.
  - **The deploy step** checks that its transaction holds the lock, and refuses to deploy otherwise.
  - **POST_GIT** releases the lock whatever its SYNC does. A transaction that finds the lock held by
    another one (it lost it as stale) leaves it alone.
  - Verified in the VM: a held lock makes a fetch wait and say so; of two simultaneous pushes from
    the same base, one lands and the other is rejected as not a fast-forward (`tests/vm/push-flow.fish`).
