# Open questions

When a question is answered, the answer moves into the spec section named next to it, and the
question moves to "Answered" at the bottom. `F-n` refers to the findings in
`90-fish-version.md`.

## Happy path: needed now

(none left)

## Features: decide before implementation

- **Q10.** Should detection also run without a git operation (timer + alert)?
- **Q11 → §8 [draft].** Checks before a deploy goes live and actions after it (reloads, composer,
  cache clear), declared in `.gitofish.yml` under `on_deploy`. To agree: the split into checks and
  actions, the format, when they run.
- **Q74.** Checks and actions in the content module (§8.4). The file owner is shared by all sites,
  so a command run as the file owner that runs the repo's code gives one site's developers the files
  of every site. Options:
  - **(a) etc module only, for now.** Content sites keep doing their builds before the push
    (`vendor/` committed) and their reloads by hand. Nothing to weaken. *(recommended first step)*
  - **(b) Commands the admin allows,** in the installer configuration per repo (`after_deploy:
    systemctl reload php8.2-fpm`), with a sudo rule the installer writes for exactly that command;
    `.gitofish.yml` can only name them. Safe for reloads; nothing that runs the repo's code.
  - **(c) One file owner per site,** so that the repo's code can run as that site's own owner.
    The model for `composer install` and cache clears, but a change to T3 and to the installer:
    a module of its own.

## etc and homes (later modules)

- **Q14.** Home directories as a module: which users, and are they deployed through the etc
  instance (owner root)? Secrets such as `.ssh`, private keys and shell history: should they
  be excluded?
- **Q71.** Package managers other than apt (dnf) for §7.8.

## Deferred to the failure pass (§6)

(none left)

## Answered

- **A1 → P1.** Many repos, each with its own work tree.
- **A2.** The work tree is a separate clone.
- **A3 → P2.** A change is anything git can detect and commit.
- **B1.** Both gitolite triggers and git hooks are used.
- **B2.** The commit author is configured up front.
- **Deploy branch → P1.** `GTF_BRANCH`, default `deploy` (not `main`, which people may already use).
- **Q1 → P1.** Other branches are allowed, governed by `gitolite.conf`, and never deployed.
- **Q2 → P3.** The deployed files are the truth; force-syncing the bare repo is a feature.
- **Q3 → P5.** Rights are always limited as much as possible.
- **Q4 → DEPLOY 3.** A pointer to an older submodule commit is allowed (fish does the same).
- **Q5 → CREATE 1.** An existing tree directory makes creation fail (see Q5b).
- **Q7 → P7.** A second operation waits.
- **Q8 → CREATE 3.** `REMOVE_DOT_GIT` hides from the code in the tree that it is in a git repo.
- **Q13.** Separate gitolite instances per hosting user stay.
- **Q19.** Per-repo config stays as gitolite options.
- **Q18 → §3.3.2.** Gitolite from GitHub, pinned (`v3.6.15` + commit hash).
- **Q20 → §3.4.** gitofish manages all access rules.
- **Q21 → §3.** Re-running the installer, upgrade and uninstall: not for now.
- **Q17 → §3.** Phase 1: config file + keys up front, as in fish. Phase 2: an interactive
  installer.
- **Q48 → §3.1.** The installer runs on the dev machine and does as much as possible over SSH.
- **Q49 → §3.2.** The configuration is YAML.
- **Q50 → §3.2.** The installer does not rename the server; the test VM's hostname comes from Vagrant.
- **Q51 → §3.2.** Modules are optional; phase 1 is `content` only.
- **Q53 → §3.5.** The server binary is a static musl build.
- **Q52 → §3.4.** Broken access rules in a `gitolite-admin` push produce a warning, never a
  rejection.
- **Q54 → §3.1.** The phase 1 installer is fish; phase 2 is probably Rust.
- **Q47 → §4.3, `ci/vm.fish`.** Snapshots are rebuilt automatically when a hash of their inputs
  changes.
- **T1–T10 → §5.3, §5.4.** Tightest permissions first; relax only when tests show the need.
- **T9 → §5.4.** One file owner (`content`) for now; per-repo owners later.
- **Q6 → §5.4.** Loop avoidance through the fixed gitolite user named in the sudo rule (T6).
- **Q34 → §5.3 T6.** There is no file owner key any more.
- **Q55 → §5.4.** Runtime group membership is added automatically by a root helper, restricted
  by an allowlist.
- **Q56 → §5.4.** The default runtime group allowlist is `[ www-data, web-* ]`, with glob patterns.
- **Q16 → §7.7.** Built-in validators (`visudo --check`, `sshd -t`) after the checkout, before the
  ref moves; a failure restores the tree and rejects the push. A push can't turn them off.
- **Q68 → §7.6.** Secrets in the etc repo: the private keys (`ssh/ssh_host_*_key`,
  `ssl/private/`) are ignored; `shadow` and `gshadow` stay tracked: a change there must show up. Every
  clone must be kept as private as `/etc`.
- **Q69 → §7.4.** A path no rule of `.gitofish.yml` matches gets `root:root`, files `0600`,
  directories `0700` (`0700` for an executable file): the same mechanism as the content module, with
  owners. Modes stay exact.
- **Q73 → §7.6.** An adopted history keeps its private keys unless the admin lists them in
  `scrub_history`: the installer then removes them from every commit, before anyone clones. It warns
  when a history holds keys and nothing is scrubbed. No rewrite after installation: a new key instead.
- **Q72 → §7.6.** Removing etckeeper at adoption needs the admin's approval: `remove_etckeeper: true`
  in the configuration; without it the installer stops before changing anything.
- **Q70, Q15 → §7.8, §7.10.** No etckeeper. gitofish's own apt hooks record each apt run as a commit
  named after the packages, after committing any earlier change as `SECURITY`. A hook never stops apt.
- **Q28 → §6.1 E1.** A tree that is missing, or whose tracked files are all gone at once, after
  it was deployed: fail with a message, record nothing.
- **Q29 → §6.1 E5.** Stale git locks are removed with a warning: under the repo lock, any git
  lock is left by a crashed run. A pid in git's lock files is not possible (libgit2 writes the
  new index into `index.lock`) and not needed (the repo lock has the pid and start time).
- **Q25 → DEPLOY.** A failed deploy restores `old`: forced checkout that also removes files the
  deploy added, submodules aligned back (added ones removed, removed ones fetched again), then
  `.gitofish.yml` of `old` applied. On the first push the tree is left as it is.
- **Q30 → DEPLOY 2.** Submodule URLs must resolve to `gitofish://gitolite/<repo>` (relative
  URLs like `../css`); anything else fails the deploy.
- **Q31 → FIX-PERMISSIONS.** Superseded by Q64: no script. An invalid `.gitofish.yml` or a mode
  that can't be set fails the deploy, which restores `old`.
- **Q32 → §6.2.** No rehash on every SYNC: libgit2 compares the ctime (Q67).
- **Q9 → §5.4.** The file owner (`content`) owns the git dirs, `0700` under `/var/lib/gitofish`.
- **Q67 → §6.2.** Hardening with libgit2: an allowlist of the git dir's config (what gitofish
  writes), comment-only `info/exclude` and `info/attributes`, assume-unchanged and skip-worktree
  bits cleared, nested repos refused. No rehash on every sync (Q32): libgit2 compares the ctime.
- **Q65 → DEPLOY 2.** A repo is checked out in one place only, enforced with claims: a submodule
  repo shared by two sites, or a deployed repo also used as a submodule, would have both
  checkouts force-push their server commits over each other's. Two places need two repos.
- **Q66 → P1, §3.** The instance's default branch is configurable (`branch`, default `deploy`):
  the default of `GTF_BRANCH`, git's `init.defaultBranch` for the hosting user (so repos the
  admin adds later get `HEAD` on it), and the binary's default (`branch` in gitofish.yml).
  gitolite's POST_COMPILE trigger also points `HEAD` of each repo with `GTF_BRANCH` at it.
- **Q64 → FIX-PERMISSIONS.** Permissions are declared by the developer in `.gitofish.yml` in
  the repo and applied by gitofish as the file owner, without root. They change with the code
  that needs them, and pushing to the repo gives no root access. Not etckeeper's way of
  snapshotting the server's modes: git can't carry modes from the developer's machine, so
  there is nothing on the server to snapshot that gitofish didn't set itself. Replaces T10's
  root-owned permission scripts and their sudo rule.
- **Q63 → §6.** `core.fileMode` stays `true`: a changed executable bit on the server is a
  change like any other. If the server's permissions differ from what the developer committed,
  the developer gets a server commit once; after merging it, both sides agree.
- **Q62 → §2.1 P3.** A diverged submodule is force-pushed like any repo, even when that drops
  submodule commits the developer pushed but hasn't deployed yet. Intended: the developer has the
  work locally. The server repos serve to deploy, always in sync with the checkout, and other
  branches serve the developer as a backup if they want one.
- **Q58 → §2.4.** The lock file is `/var/lib/gitofish/<repo>.lock`.
- **Q59 → §3.3.** The server configuration stays YAML (`/etc/gitofish/gitofish.yml`).
- **Q61.** The Rust port starts fresh; the old sketch (git2 with ssh, post-receive, log file) is
  in git history.
- **Q57 → §2.4, §91.2.** The binary uses libgit2 (with its own transport to gitolite), not the
  git command line. Verified in the VM.
- **Q22 → §4.** The host is the dev machine; one VM is the server.
- **Q23 → §4.2.** The current Debian stable (13). The box is Q45.
- **Q41.** Gitolite tests run in the VM, not on the host.
- **Q42 → §4.1.** No web server or PHP in the VM. gitofish is not website-specific.
- **Q43 → §4.2.** One distro during development; others maybe at release time.
- **Q44 → §4.3.** Snapshot `clean` for iterations; a from-scratch run MUST work too.
- **Q24 → §4.1, §4.4.** Host tests never need sudo; anything multi-user runs in the VM. The
  end-to-end tests are driven from the host.
- **Q45 → §4.2.** `bento/debian-13.1` on VirtualBox.
- **Q46 → §4.3.** Snapshots `provisioned` (after `apt full-upgrade`) and `installed`.
- **Q27 → P6.** A fetch also fails when SYNC fails.
- **Q33 → §5.1.** Upload directories are not tracked and must not be executable.
- **Q35 → SYNC 3, F-17.** Push only when the tree is ahead or diverged; this is the original
  fish rule (`76d1e9f`), lost in `d86b115`.
- **Q36 → DEPLOY 2.** Removed submodules are deleted from the tree.
- **Q37 → 2.4.** Lock from PRE_GIT to POST_GIT, with `GL_TID` for stale detection. This is
  new; fish had no lock.
- **Q26 → CREATE 3.** All `.git` gitfiles are removed; gitofish passes the repo explicitly.
- **Q5b → CREATE 1.** An empty pre-existing directory is allowed.
- **Q12 → SYNC 2.** The commit message stays; the commit already lists the files.
- **Q39 → FIX-PERMISSIONS (superseded by Q64).** Permissions, including upload directories, are the root-owned
  script's job.
- **Q40 → P8.** A failed checkout fails the push: the deploy happens before the ref update.
- **Q38 → §5.1.** The tightest permissions that work: in practice `r` on PHP files and `x` on
  directories.
- **Rust scope → §1.5.** The Rust binary replaces the gitofish server parts (hooks and
  scripts), with a subcommand per role. Gitolite stays as it is.
