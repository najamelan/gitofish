# 91. VM experiments: what was verified, and what it changed

**This file records experiments, not normative rules.** The rules they led to are in the
sections they point to.

## 91.1 2026-12-08: deploy, permissions and the file owner without SSH

**Setup.** `bento/debian-13.1` (13.8, git 2.47), restored from `provisioned`. Gitolite
`v3.6.15` (commit `782b05f…` checked) was installed by hand as in §3.3. Users, groups,
directories and sudoers followed §5.4. gitofish was replaced by fish stand-ins:
- a `reference-transaction` hook in `LOCAL_CODE/hooks/common`;
- a deploy script in place of the binary;
- the remote wrapper for the file owner.

The host played the developer, over real SSH with an ed25519 key registered as gitolite user
`admin`. Repos: `website`, with a submodule `css` (relative URL `../css`). The scripts were
throwaway and are not kept; the results are below.

**Result: 28 of 28 checks pass** after the fixes listed under "Findings".

Verified:
- **H1 first push:** CREATE plus DEPLOY in the `prepared` stage. The tree, including the
  submodule, is deployed, and the bare repo's `deploy` equals the tree's `HEAD`.
- **H4 normal push:** deploys. A new directory gets `www-data` with mode `2750`.
- **P8:** a failing deploy makes the developer's `git push` fail. The bare repo is
  unchanged, and the tree is restored to `old`. The developer sees the deploy's stderr,
  then `fatal: ref updates aborted by hook`.
- **T6:** the file owner fetches and pushes through `sudo` + `gitolite-shell`, with no SSH key.
  Its own push does not trigger the hook (loop avoidance through `GL_USER`).
- **P4:** after a server commit, a developer push that does not include it is rejected, and
  so is a `--force` push. After `pull` (merge) the push deploys, and the tree contains both
  the developer's change and the server commit.
- **T3/T4 modes:** tree files `content:www-data 0640`, directories `2750`, including inside
  the submodule and new directories. `www-data` can read the files, but cannot list
  `/srv/gitofish`, cannot write the tree, and cannot read the git dir.

### Findings

- **X-1: gitolite-shell refuses to run without `SSH_CONNECTION`** ("who the *heck* are
  you?"). The remote wrapper sets it to `127.0.0.1 0 127.0.0.1 0`, which is also what
  gitolite logs as the origin. sudo keeps `SSH_ORIGINAL_COMMAND`, `SSH_CONNECTION` and
  `GIT_PROTOCOL` for exactly that one command. → §5.4.
- **X-2: fetching by hash on the first push needs protocol v2.** The bare repo has no refs
  yet. With protocol v0, git fails with `no matching remote head`. git must treat the wrapper
  as OpenSSH (`ssh.variant=ssh`) so that it passes `GIT_PROTOCOL`, and must use
  `protocol.version=2`. → §2.4.
- **X-3: CREATE cannot clone,** because on the first push the bare repo has no refs. CREATE is
  `git init --separate-git-dir` + `remote add gitolite` + fetch by hash + `checkout -B`. →
  §2.2.
- **X-4: relative submodule URLs resolve against the upstream remote of the branch.** Without
  an upstream, git resolves `../css` against the tree's own path. CREATE sets
  `branch.<deploy>.remote = gitolite` and `branch.<deploy>.merge`. → §2.2.
- **X-5: gitolite creates bare repos with `HEAD → refs/heads/master`.** A repo with only a
  `deploy` branch then clones with nothing checked out (for example `git submodule add`
  without `-b`). gitofish must point `HEAD` of every managed repo and submodule repo at the
  deploy branch. → §3.3.
- **X-6: the tree's `.git` gitfile is readable by the runtime user** and reveals the git dir's
  path. It cannot read the git dir, but this confirms the value of `GTF_REMOVE_DOT_GIT`.
- **X-7: git run by hand as `content`, outside gitofish,** uses the default umask `0022` and
  creates world-readable files in the git dir. They stay unreachable, because
  `/var/lib/gitofish` is `0700`. The parent directory is the real protection; keep it.
- **X-8: sudo keeps the caller's working directory.** The callers' working directories (the
  bare repo, the tree) are not accessible to the target user. Every program started through
  sudo must `cd /` first.
- **X-9: the gitolite rc needs two edits:** `LOCAL_CODE` pointing to gitofish's gitolite dir,
  and `GIT_CONFIG_KEYS` allowing `uploadpack\.allowAnySHA1InWant`, so that `gitolite.conf`
  can set it per repo. Whether v2 needs that key at all was not isolated; it stays set. →
  §3.3.
- **X-10:** on a branch creation, gitolite prints `WARNING: ref create/delete ignored for
  purposes of merge-check`. This is harmless.
