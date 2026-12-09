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
  `protocol.version=2`. → §2.4. *Superseded by X-11: this is a check of the git command line;
  the binary uses libgit2 over v0.*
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

## 91.2 2026-12-09: the server side with libgit2, without the git command line

**Question (Q57):** can the gitofish binary do SYNC, CREATE and DEPLOY with libgit2 (`git2`
0.21, libgit2 1.9.7) instead of the git command line? libgit2 has no protocol v2 (X-2), and
the `git2` crate cannot run an ssh command (`core.sshCommand`).

**Setup:** a throwaway Rust program, built static for musl, installed in the `installed`
snapshot as `/usr/local/lib/gitofish/gitofish`, so the real triggers and the
`reference-transaction` hook call it. It registers its own transport for `gitofish://`
URLs: the remote of the tree is `gitofish://gitolite/<repo>`, and for each connection the
transport runs the remote wrapper (`remote gitolite "git-upload-pack '<repo>'"`) and speaks
the git protocol (v0) over its stdin and stdout. No git command line is involved on the
file owner's side. The developer's side is real git on the host, over SSH.

**Result: 6/6 scenarios pass.**
1. First push of `website` with a submodule `css` (relative URL `../css`): CREATE, fetch
   `new` by hash from the bare repo that has no refs yet, check out, clone the submodule.
   Tree `content:www-data 2750`, files `0640`.
2. A fast-forward push.
3. H6: the developer pushes `css`, then the bumped pointer in `website`. The submodule is
   fetched through the transport and checked out on `deploy`.
4. A server change: SYNC commits it and pushes (ahead). The developer's next push is rejected
   (`fetch first`); after a fetch the developer sees the server commit and its file. A second
   SYNC finds the trees equal and does nothing.
5. The tree's `deploy` diverged from the bare repo's: SYNC force-pushes.
6. A failing deploy: the push is rejected, the bare repo's `deploy` is unchanged, the tree is
   back at `old` and clean.

### Findings

- **X-11: libgit2 fetches by hash from a bare repo without refs, over protocol v0.** X-2 is a
  check of the git command line, not of the protocol: with `uploadpack.allowAnySHA1InWant`,
  `git-upload-pack` serves the unadvertised commit. Protocol v2 is not needed, and neither is
  `GIT_PROTOCOL` through sudo (removed from the sudoers file, §5.4). → §2.4.
- **X-12: the transport is `git2::transport::register("gitofish", …)` with a stateful
  (`rpc = false`) smart transport.** libgit2 reuses the stream of `UploadPackLs` for
  `UploadPack` (and the same for receive-pack), so the wrapper runs once per connection.
  `register` is `unsafe` (process-global, must happen before any remote is used): call it
  once at the start of `main`. → §2.4.
- **X-13: `Repository::init_opts` with a separate work tree needs `no_dotgit_dir(true)`,**
  otherwise libgit2 creates `<git dir>/.git/`. With it, the tree's `.git` gitfile says
  `gitdir: <git dir>/`, and submodule git dirs go to `<git dir>/modules/<name>`, with a
  relative gitfile in the submodule's tree. → §2.2 CREATE.
- **X-14: moving the checked-out branch:** `Repository::branch(…, force = true)` refuses to
  move the branch HEAD points to. `Repository::reference("refs/heads/<deploy>", …, force)`
  does it.
- **X-15: every error after the tree is first changed must restore `old`,** not only a failure
  of the deploy itself. In a first version of the program, an error *after* the checkout
  rejected the push but left the new files in the tree. → §2.2 DEPLOY.
- **X-16: submodules with libgit2:** `Submodule::init` resolves `../css` against the URL of
  `branch.<deploy>.remote` (X-4) to `gitofish://gitolite/css`, so the transport serves
  submodules too. `Submodule::update` clones a missing submodule (its remote is then named
  `origin`: rename it to `gitolite`) and fetches a missing commit. It is not recursive:
  gitofish walks the submodules itself. → §2.2.
- **X-17: static musl build:** `git2` with `default-features = false` (no OpenSSL, no
  libssh2) and the `vendored-libgit2` feature. The build host needs a musl C compiler
  (`musl-gcc`, package `musl` on Arch) for libgit2's and zlib's C code. The result is a
  `static-pie` executable. → §3.5.
- **X-18: what the developer sees when a deploy fails** (git 2.47 on the server): the
  binary's message, then `fatal: ref updates aborted by hook`, `send-pack: unexpected
  disconnect while reading sideband packet` and `fatal: the remote end hung up unexpectedly`.
  The push exits non-zero. The last two lines are noise from git; the binary's message has to
  be clear on its own.


## 91.3 2026-12-09: etckeeper, and `/etc` with its git dir elsewhere

**Question:** what does etckeeper (1.18.22, Debian) record and do, and what still works when
`/etc/.git` is a gitfile pointing to a git dir elsewhere, as gitofish lays its trees out (§7)?

**Setup:** the VM after `ci/vm.fish test-tutorial`, `apt-get install etckeeper`. etckeeper initialises
`/etc/.git` itself and makes an initial commit. Then `/etc/.git` was moved to
`/var/lib/gitofish-probe/etc.git`, replaced by a gitfile, and `core.worktree` set to `/etc`.

### Findings

- **Metadata:** `/etc/.etckeeper` is a shell script, `mkdir -p` (empty directories) and `maybe chmod`,
  `maybe chown`, `maybe chgrp`. It has a line for **every** tracked regular file (656 of 656) and
  directory (202); symlinks (516) have none. Owners and groups are recorded only when not root (5
  `chgrp` lines: `shadow`, `gitofish`). Paths are single-quoted, a `'` written as `'"'"'`.
- **Restoring** (`init.d/20restore-etckeeper`) sources `.etckeeper` as root: `. ./.etckeeper`.
- **Storing** runs from a git `pre-commit` hook that etckeeper installs (`etckeeper pre-commit`). The
  git command line runs it; libgit2 doesn't run hooks.
- **Secrets are committed by default:** `shadow`, `shadow-`, `gshadow`, `gshadow-` and the ssh host
  private keys are tracked.
- **etckeeper's own commits:** `DPkg::Pre-Invoke` and `Post-Invoke` hooks (commit uncommitted changes
  before an apt run, commit apt's changes after it), and a daily systemd timer.
- **With a gitfile:** `etckeeper pre-commit -d /etc` still works (rewrites and stages `.etckeeper`).
  `etckeeper unclean` is always false and `etckeeper commit` says "etckeeper is not yet enabled for
  /etc": both test `[ -d .git ]`. So the apt hooks and the timer do nothing: two `apt-get install`
  runs, one with an uncommitted change in `/etc` before it, left no commit.

### What changed in the spec

§7 doesn't use etckeeper (§7.10): its metadata would be a second source of truth, restored by sourcing
it as root; its commits need `/etc/.git` to be a directory and run outside gitofish's lock. Owners and
modes go into `.gitofish.yml`, package installs are recorded by gitofish's own apt hooks, the checkout
runs under umask `0077` (etckeeper's README warns about the window in which a new `shadow` is world
readable). Q68 (secrets) follows from the findings.
