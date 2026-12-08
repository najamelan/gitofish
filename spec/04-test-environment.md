# 4. Test environment  [draft]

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
- L2 needs the git logic of the binary to be callable without sudo and with a path as the
  gitolite remote. The production code path for everything else MUST be the same.
- Every path (install dir, log file, lock dir) MUST be configurable.
- L2 creates its repos in a fresh temp dir on tmpfs (`$XDG_RUNTIME_DIR` or `/dev/shm`) per
  test, and deletes it afterwards.
- In L2, git's global and system config and the user's hooks are disabled
  (`GIT_CONFIG_GLOBAL=/dev/null`, `GIT_CONFIG_NOSYSTEM=1`, an empty template dir). The
  developer's machine has a global pre-commit hook that would otherwise interfere.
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

All layers are Rust tests in the `gitofish` crate. L3 (end-to-end) tests are opt-in
(`#[ignore]`, or behind a cargo feature) and are driven entirely from the host:
- the developer side is real `git push`/`git fetch` on the host, against the VM;
- server-side setup and checks are SSH commands into the VM (`stat`, `sudo -u … test -r`, …).
