# 4. Test environment  [agreed, as built]

Goal: every statement in this spec is covered by at least one test.

## 4.1 Test layers

| Layer | Runs on | What it covers |
|-------|---------|----------------|
| **L1 unit** | host, `cargo test` | Pure logic: argument and env parsing, the decision table of SYNC step 3 (equal/behind/ahead/diverged), the lock-file format, building git command lines (hardening flags, `--git-dir`/`--work-tree`) |
| **L2 repo** | host, `cargo test`, repos on a RAM disk | The gitofish git logic against real git repos prepared in specific states (clean, server change, nested submodules, diverged, removed submodule, `REMOVE_DOT_GIT`, …). Everything runs as the current user, with path remotes, **no sudo, no SSH, no gitolite**. |
| **L3 VM** | one Vagrant VM, driven from the host | **Everything that involves gitolite, several users, sudo, SSH or ownership:** the installer run from the host, the trigger and hook wiring, gitolite's access rules, the deploy-before-update mechanism (P8), loop avoidance and locking with real users, permissions, and the fish test cases (§90.4) end to end. |

Rules:

- **Host tests never need sudo**, and never touch anything outside their temp directory.
- If a test needs a second user, it belongs in L3.
- L2 needs the git logic of the binary to be callable without sudo and without gitolite. The
  production code path MUST be the same, the transport included: the tree's remote is a
  `gitofish://` URL as on a server, but the remote wrapper is a stand-in that runs
  `git-upload-pack`/`git-receive-pack` directly on a bare repo. A path remote is not an option:
  libgit2's transport for paths can't fetch a commit no ref points to, which DEPLOY depends on.
- A developer's push is simulated the way the deploy hook sees it: the commit is in the bare
  repo's object store, DEPLOY runs, and only then does the bare repo's branch move.
- Every path (install dir, log file, lock dir) MUST be configurable.
- L2 creates its repos in a fresh temp dir on tmpfs (`$XDG_RUNTIME_DIR` or `/dev/shm`) per
  test, and deletes it afterwards.
- In L2, git's global and system config and the user's hooks are disabled. The binary ignores
  them itself (§2.4, libgit2 runs no hooks); the stand-in wrapper runs git with
  `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_NOSYSTEM=1`. The developer's machine has a global
  pre-commit hook that would otherwise interfere.
- **No web server or PHP in the VM.** gitofish deploys files; serving them is out of its
  scope. Permission tests check access as the relevant users directly.

## 4.2 The VM

- **The developer side is the host.** The installer and the test driver run there, as they
  would for a real user. One VM plays the server.
- **Distro: the current Debian stable**, Debian 13 "trixie". One distro only during
  development; running the suite on other distros is a release-time concern.
- **Box and provider:** `bento/debian-13.1` on **VirtualBox** (which the host has). This is
  the same build as `bento/debian-13` (202510.26.0, amd64), but its name is pinned to the
  13.1 point release.
- **Provisioning** puts the box into the state of "a freshly rented server":
  - `apt full-upgrade` to the latest point release, so the age of the box does not matter
    beyond download time;
  - an admin user with sudo;
  - the host's SSH key.

  Nothing gitofish-specific: installing gitofish is the installer's job, and that is what
  L3 tests.

## 4.3 Running the VM tests

The VM state is built in stages, with a VirtualBox snapshot after each one, so that
iterations never repeat slow steps:

| Snapshot | State | Taken after | Used by |
|----------|-------|-------------|---------|
| `provisioned` | fresh server: `apt full-upgrade` done, admin user, host SSH key | provisioning | installer tests |
| `installed` | gitofish installed by the installer with the test configuration | installer run | push-flow (e2e) tests |

- A test run restores the snapshot it starts from.
- A snapshot is rebuilt automatically when what it depends on changes. Its name carries a
  hash of its inputs (`provisioned-<hash>`), which `ci/vm.fish` checks:
  - `provisioned` depends on every file in `vm/`;
  - `installed` depends on the installer, the installed server parts and the test
    configuration.
- **From scratch:** the same suite also runs from nothing (`vagrant destroy`, `up`, provision,
  install). This MUST always work, but is not needed on every iteration (e.g. before merging
  and before a release).

## 4.4 Test driver

**The language of a test follows what it tests.** Tests of Rust code are Rust tests; checks
that files, users, modes and configuration are in place are fish scripts, like the installer
that puts them there.

- **L1, L2:** Rust tests in the `gitofish` crate.
- **Installer checks:** `ci/vm.fish test-install` restores (or builds) the `installed`
  snapshot and runs `tests/vm/install-checks.fish`, which:
  - uploads `tests/vm/install-checks-server.fish` and runs it as root in the VM: packages,
    gitolite's commit, modes and owners of every path in §5.4, users and groups, sudoers (what
    each user may and may not run, checked with `sudo --list`), the rc as gitolite reads it
    (`query-rc`), the access rules (`gitolite access`), the `GTF_*` options, `HEAD`, the hook
    links, the remote wrapper, and `join-runtime-group`;
  - then checks from the host, as the developer: over real SSH with the admin key, clone
    gitolite-admin, and see that git operations on a managed repo reach the gitofish binary.
  The expected values are written out in the checks, from the test configuration and the spec,
  not read from the installer: the checks are an independent description of the result.
  Output: one `PASS`/`FAIL` line per check; the exit status is the number of failures.
- **Push-flow tests:** `ci/vm.fish test-push` builds the static binary, restores the
  `installed` snapshot and runs `tests/vm/push-flow.fish`, which installs the binary over the
  placeholder and runs, as the developer: H1, H3, H4, H5, H6 (submodules), H8, H9, a failing
  deploy, FIX-PERMISSIONS (`.gitofish.yml`, uploads by the runtime user), a repo added through
  `gitolite-admin` with a new runtime group (POST_COMPILE), `GTF_REMOVE_DOT_GIT` with a
  submodule, and a refused runtime group. Fish, like the install checks: the developer side is
  real `git push`/`git fetch` on the host, server-side setup and checks are SSH commands into
  the VM. This is the quick loop: the `installed` snapshot doesn't depend on the Rust code.
- **Release check:** `ci/vm.fish test-e2e` builds the static binary, restores `provisioned`,
  runs the installer with `binary:` set (the test configuration, written to `vm/.state`), then
  the install checks with `--binary` (the real binary instead of the placeholder) and the push
  flow, with nothing installed by hand. Then the etc module's tests (`test-etc`, below) and running
  the installer again (`test-reinstall`, below). No snapshot is taken.
- **The book's tutorial:** `ci/vm.fish test-tutorial` builds the static binary, restores
  `provisioned`, and runs `tests/vm/tutorial.fish`. It executes the code blocks of
  `book/src/tutorial.md` themselves, read from the markdown, against the VM playing
  `server.example.org` (an `ssh` wrapper first in `PATH`, a scratch `HOME`): sudo for `admin`,
  nginx, the installer, the first push, the page served, a server change rejected, fetched and
  merged. Then, on the same server, the examples of the gitolite-admin chapter: the clone and
  its `gitolite.conf` compared with the book, a second developer and his rights, a site with its
  own runtime group, a repo used as a submodule through the submodules chapter's commands. The
  installation has the etc chapter's `etc` section too: at the end, its clone (only alice can read
  it) and its first change (`motd`, live with its mode). A change to these chapters that breaks them
  fails this test. No snapshot is taken.
- **The etc module:** `ci/vm.fish test-etc` builds the static binary and runs `tests/vm/etc.fish`
  twice from `provisioned`: on a plain `/etc`, and on one etckeeper manages (the installer must
  stop without `remove_etckeeper`, and keep the history with it). Then: the adoption (gitfile, git
  dir, the clone equals `/etc`, no server commit after it, no private keys), deploys with owners
  and modes, `chmod`/`chgrp` on the server recorded and reverted, a broken `sudoers` and
  `sshd_config` rejected, `apt-get install` committed after a separate `SECURITY` commit, checks
  and actions (§8: nginx installed, a broken `nginx.conf` refused with nginx untouched, a good one
  served after the reload, an action's output and a failed action shown to the developer with the
  push kept, a changed unit file needing no daemon-reload after the push), and isolation from the
  content instance. No snapshot is taken.
- **Running the installer again:** `ci/vm.fish test-reinstall` builds the static binary and runs
  `tests/vm/reinstall.fish` from `provisioned`: the scenarios of §3.6 Tests, one installation run
  again and again, then the periodic check (§9.5) turned on and off again. No snapshot is taken.
- `vm/.state/` (not in git) holds the ssh config for the VM (`default`: the vagrant user,
  `git`: the developer `admin` talking to gitolite) and the admin key of the current
  `installed` snapshot. The key is generated when that snapshot is built, never committed.
