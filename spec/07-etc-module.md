# 7. The etc module  [agreed]

Managing `/etc` with gitofish: the server's configuration is a repo you clone, change and push,
and every change made on the server (by hand, by a package install, by an attacker) shows up as a
server commit, including a changed owner or mode.

The module reuses everything of §2: SYNC, DEPLOY, CREATE, the lock, FIX-PERMISSIONS and its
`.gitofish.yml`, the hardening of §6.2, P1–P8. It doesn't use etckeeper (§7.10). What differs:

| | content module | etc module |
|---|---|---|
| file owner | `content`, no root command | **`root`** |
| tree | new and empty at the first push | **`/etc`, which exists**: adopted at install (§7.6) |
| `.gitofish.yml` | modes | **modes and owners** (§7.4) |
| defaults | `content:<runtime group>`, files `0640` (`0750` executable), directories `2750` | **`root:root`, files `0600` (`0700` executable), directories `0700`** |
| paths it sets | every path the file owner owns | **every tracked path** |
| owner and mode changed on the server | not detected (only the executable bit) | **recorded** in `.gitofish.yml` (§7.5) |
| a bad push | breaks a site | **can lock everyone out**: validated first (§7.7) |
| package installs | – | **recorded and attributed** (§7.8) |

## 7.1 Threat model

- **Push access to `/etc` is root access.** Whoever can push to its deploy branch can write
  `sudoers`, `cron.d`, systemd units. gitofish doesn't try to limit that; it makes every such change
  a reviewed commit. The admins of the etc instance MUST be the server's root admins.
- **The hosting user of the etc instance is root-equivalent.** It runs gitofish as root through
  sudo, and holds the bare repo whose commits gitofish deploys. It MUST be a separate user from the
  content instance's (Q13), with no login other than gitolite's forced commands.
- **A compromised runtime user or content file owner MUST NOT reach `/etc`'s history or bare
  repo.** The git dir is `root:root 0700`, and nothing of the etc instance lies in a directory
  another user owns (§7.3).
- **gitofish never executes code from the repo as part of its own work.** `.gitofish.yml` is data it
  parses. The validators of §7.7 are installed programs, not repo content. (What the deployed files
  do once they are live, `cron.d` and the like, is the point of deploying them.)
- **Every clone holds secrets:** the hashes in `shadow`, passwords in configuration files. A clone
  must be kept as private as `/etc` itself; the book says how (a directory only you can read, umask
  `077`).

## 7.2 The instance

A separate gitolite instance (Q13), installed by the installer when its configuration has an `etc`
section:

```yaml
etc:
  hosting_user: gitetc          # default
  branch:       deploy          # default: the deploy branch of the content instance
  remove_etckeeper: false       # default; true is required to adopt a server that uses etckeeper (§7.6)
  admins:
    - name: alice
      key:  ~/.ssh/id_ed25519.pub
```

| | Default |
|---|---|
| hosting user | `gitetc`, home `/home/gitetc` `0700`, member of `gitolite` |
| file owner | `root`, fixed; also its gitolite name in the access rules |
| repo | `etc`: `GTF_TREE = /etc`, `GTF_GITDIR = /var/lib/gitofish-etc/etc.git` |
| sudoers | `gitetc ALL = (root) NOPASSWD: /usr/local/lib/gitofish/gitofish --config /etc/gitofish/etc.yml *`: the binary as root, with the etc instance's configuration only |
| configuration | `/etc/gitofish/etc.yml` (`root:root 0600`): `file_owner: root`, `git_dirs: /var/lib/gitofish-etc`, `remote: /usr/local/lib/gitofish/remote-etc` |
| remote wrapper | `remote-etc`: the content instance's wrapper, for `gitetc` and the gitolite name `root` |
| gitolite code | `LOCAL_CODE = /usr/local/lib/gitofish/gitolite-etc`: the same triggers and hook, calling gitofish with `--config /etc/gitofish/etc.yml` |

The access rules are those of §3.4 with `root` as the file owner. There is one repo; more trees
owned by root are not part of this module.

**A root tree.** The binary stays generic: what §7.4 and §7.5 describe applies to any tree whose file
owner is root, which gitofish knows from its effective uid. In the etc module that is `/etc`.

- `GTF_RUNTIME_GROUP` is not used.
- The validators of §7.7 always run in a root tree: there is no option to turn them off.
- **Submodules are refused** in a root tree: DEPLOY fails if `.gitmodules` exists.

## 7.3 Layout

| Path | Owner | Mode | |
|---|---|---|---|
| `/var/lib/gitofish-etc/` | `root:root` | `0700` | the git dir, lock, claims and package list of the etc repo |
| `/var/lib/gitofish-etc/etc.git` | `root:root` | `0700` | the git dir |
| `/etc/.git` | `root:root` | `0600` | the gitfile (CREATE) |
| `/home/gitetc/repositories/etc.git` | `gitetc` | `0700` | the bare repo |

As in the content module, the git dir is outside the tree. Not under `/var/lib/gitofish/`: that
directory belongs to `content`, which could rename or replace what is in it.

## 7.4 Owners and modes: `.gitofish.yml`

FIX-PERMISSIONS (§2.2) as in the content module, with these differences in a root tree:

**Rules may name an owner and a group** after the mode: `<mode> [<user>][:<group>]`.

```yaml
permissions:
  "**"                  : 0644                 # most of /etc
  shadow                : 0640 root:shadow
  gshadow               : 0640 root:shadow
  sudoers               : 0440
  sudoers.d             : 0750
  "sudoers.d/*"         : 0440
  postfix/sasl_passwd.db: 0600 postfix
  ssl/private           : 0710 root:ssl-cert
```

- Without a user, the owner is `root`; without a group, the group is `root`. `postfix` alone sets the
  owner, `:ssl-cert` alone the group.
- Users and groups are names, resolved on the server. One that doesn't exist fails the deploy.
- In a content tree, an owner or group is an error: the file owner can't change owners.

**Defaults:** `root:root`, files `0600` (`0700` when executable, git's executable bit), directories
`0700`. A path no rule matches gets them, so a file nobody declared is readable by root only (Q69).

**Directories** follow the rule of §2.2 (each read bit also gives search, the owner always has `rwx`),
**without** the forced setgid bit: `/etc` doesn't use it. An explicit setgid in the rule (`2750`)
still sets it.

**Modes are exact,** as in the content module: a rule's mode is what the file gets. A rule that sets
the executable bit differently from what was committed makes a server commit (Q63).

**Only tracked paths, and the directories that hold them,** are set. Untracked and ignored files in
`/etc` (`mtab`, `adjtime`, `ld.so.cache`, a package's runtime state) are left alone: the content
module's walk of the whole tree would make them `0600`. The tree's root, `/etc` itself, is left alone,
as in the content module. Symlinks are never followed and never changed.

**During the checkout,** the umask is `0077`: a new or rewritten file is `0600` `root:root` until
FIX-PERMISSIONS gives it its mode and owner. A new version of `shadow` is never readable by others,
not even for a moment.

## 7.5 Owner and mode changed on the server

In a root tree, SYNC also compares every tracked path's owner, group and mode with what
`.gitofish.yml` declares for it (its last matching rule, or the default). For every difference, it
**appends an exact rule** for that path to `.gitofish.yml`, so that the file again says what is on
disk (P3), and the server commit shows it:

```yaml
  # Recorded by gitofish: changed on the server.
  "shadow": 0644 :shadow
```

The developer sees the line in the `SECURITY` commit's diff, merges it, and removes it (and the next
deploy puts `0640` back), or keeps it.

- Appended rules are exact paths, double-quoted, and come last, so they win. The rest of the file is
  never rewritten: comments and order stay as the developer wrote them.
- A file created on the server is compared like any other: if its mode or owner differs from what the
  rules give it, its rule is appended in the same server commit that adds the file.
- A file deployed with its declared mode never makes a commit: the comparison is against the rules,
  not against what was there before.
- No `.gitofish.yml` yet: SYNC creates it.
- The rules compared against are those of the file in the tree, so that the commit and its rules agree.
  A file that doesn't parse (broken on the server) is left alone, with a warning: the changes are
  committed without rules. Failing would block every fetch and push, and so the fix.
- **A mode no rule can express fails SYNC** (P6), naming the path: setuid, write for others, setgid on
  a file, a directory its owner can't enter. Such a file appearing in `/etc` must not pass quietly; an
  admin looks at it and sets a mode a rule can express.
- An owner or group without a name on the server (a deleted user) is recorded by its numeric id; rules
  accept numeric ids where no such name exists.
- **A file deleted on the server takes its rule with it:** a literal rule whose path `HEAD` tracks
  but the next commit won't is removed from the file, whoever wrote it, in the same server commit.
  Otherwise every deploy would fail on it ("is not a tracked path"). A literal rule for a path that
  was never tracked stays: that is a typo, which the developer's deploy reports.
- The same recording runs in DEPLOY's step 0, the check for changes made during the push.

The content module records modes the same way, without owners (§2.2 SYNC step 1).

## 7.6 Adopting `/etc` (CREATE)

The content module refuses to deploy into a non-empty tree. `/etc` is never empty: the installer
adopts it, and the server's state becomes the first commit developers clone.

1. **The git dir.** If `/etc/.git` is a directory (etckeeper or plain git was in use), the installer
   moves it to `/var/lib/gitofish-etc/etc.git` (`mv`: `/var` may be another file system), keeping its
   history. `gitofish adopt` then renames its current branch (etckeeper uses `master`) to the deploy
   branch, sets its configuration aside as `config.before-gitofish` (gitofish accepts only the keys
   it writes, §6.2) and removes its remotes: gitolite is the only one. A repository format version 1
   (sha256, extensions) is refused. Without an existing git dir, a new one with the deploy branch
   unborn. Then the gitfile (`0600`) and `core.worktree`.
2. **etckeeper**, if installed, is removed (`apt-get purge etckeeper`): its apt hooks and timer would
   commit with the git command line, outside gitofish's lock (§7.10). Its `.etckeeper` file is
   removed from the tree: `.gitofish.yml` replaces it. **Only with the admin's approval:**
   `remove_etckeeper: true` in the configuration. Without it, the installer finds etckeeper while
   checking the server, before changing anything, and stops: it says that etckeeper will be removed,
   that its history is kept, and how to approve.
3. **`.gitignore`.** An existing one stays. Otherwise the installer writes one: the files that are
   generated or change on their own (etckeeper's list, which is good: `*.dpkg-*`, `*.ucf-*`, `*.old`,
   `ld.so.cache`, `mtab`, `adjtime`, `udev/hwdb.bin`, …). In both cases it adds a block of its own for
   **private keys** (Q68): `ssh/ssh_host_*_key`, `ssl/private/`, and Let's Encrypt's (certbot):
   `letsencrypt/accounts/`, `letsencrypt/keys/`, `letsencrypt/archive/*/privkey*.pem`. A copy lets
   anyone impersonate the server. Each line missing from the file is added, at every install: a
   reinstall adds those a newer installer knows. Certificates stay tracked: a renewal is a server
   commit, as any change. `shadow` and `gshadow` stay tracked: a new account or a changed hash
   is exactly what should show up. A file the kept history tracks and `.gitignore` now ignores is
   removed from the repo (not from the tree) by the adoption commit; **commits before it still hold
   it**, unless the admin has it scrubbed (Q73):
   - **`scrub_history`**, a list of paths relative to `/etc` in the configuration, default empty:
     the installer removes them from every commit of the history to keep (`git filter-branch
     --index-filter`, all refs, tags included, commits left empty dropped), then the old objects
     (`refs/original`, reflogs, `gc --prune=now`), and checks that no commit holds them. It adds
     each to `.gitignore`. Hashes change, which costs nothing before anyone clones.
   - With an empty `scrub_history` and a history that holds a path of the private-keys block, the
     installer warns while checking the server, lists those paths and the lines to add, and goes on:
     keeping them is the admin's choice. Who can clone `etc` is an admin of the server and can read
     the keys anyway: what is at stake is copies off the server.
   - Nothing rewrites the history after installation: once cloned, the fix for a key is a new key.
4. **`.gitofish.yml`** is generated from the state of `/etc`: one exact rule for every tracked path
   whose owner, group or mode differs from the defaults of §7.4 (`root:root`, files `0600`, `0700`
   when executable, directories `0700`), in path order. No pattern: a path added later gets the
   defaults, not a mode guessed from what was there at adoption. A check follows: computing the modes
   and owners from the generated file must give exactly what is on disk, or the installer stops.
5. Everything is committed (`gitofish: adopted the server's files`) and pushed to the new bare repo.

Steps 2 and 3, and moving the git dir, are the installer's; the rest is `gitofish adopt`, run by the
installer as root with the repo's arguments. It runs under the repo lock, held by its own process,
before the access rules let anyone push. An existing `.gitofish.yml` is kept, and must describe the
tree. A mode no rule can express stops the adoption before anything is committed, listing the paths.

## 7.7 Validation before a deploy goes live (Q16)

A broken `sudoers` takes away `sudo`; a broken `sshd_config` takes away ssh at sshd's next restart.
Either can leave nobody able to repair the server. DEPLOY therefore validates, after the checkout
and FIX-PERMISSIONS, **before the deploy branch moves**:

| Validator | Command | When |
|---|---|---|
| `sudoers` | `visudo --check --file <tree>/sudoers` (with its includes) | if `visudo` is installed and the tree has `sudoers` |
| `sshd` | `sshd -t -f <tree>/ssh/sshd_config` (with its includes) | if `sshd` is installed and the tree has `ssh/sshd_config` |

The programs are looked for at fixed paths (`/usr/sbin`, then `/usr/bin`), not in `PATH`.

A validator that fails fails the deploy: the tree is restored to `old` (P8), with its owners and
modes, and the push is rejected with the validator's output. The checks run in place, on the
deployed files, because both read their includes by absolute path. The broken files are live for
the duration of the check (milliseconds): `sudo` reads `sudoers` at each call, `sshd` only at a
restart.

The validators are part of gitofish, not of the repo or of gitolite.conf: a push can't turn them
off. Checks a repo declares (`nginx -t`) and actions after a deploy (reloading sshd, nginx) are
§8.

gitofish can't catch everything that locks people out (a wrong `authorized_keys`, a firewall rule).
The book says so.

## 7.8 Package installs (Q70)

A package install changes `/etc`. gitofish records it as its own commit, named after the packages, so
that it doesn't arrive as an unexplained `SECURITY` commit. The installer adds two apt hooks,
`/etc/apt/apt.conf.d/05gitofish`:

```text
DPkg::Pre-Invoke  { "/usr/local/lib/gitofish/gitofish --config /etc/gitofish/etc.yml apt pre  --repo etc --tree /etc --git-dir /var/lib/gitofish-etc/etc.git --branch deploy || true"; };
DPkg::Post-Invoke { "/usr/local/lib/gitofish/gitofish --config /etc/gitofish/etc.yml apt post --repo etc --tree /etc --git-dir /var/lib/gitofish-etc/etc.git --branch deploy || true"; };
```

They run as root, take the etc repo's lock like any operation (P7), and push through the remote
wrapper like SYNC.

**The lock is held from `pre` to `post`,** so that no deploy changes `/etc` while dpkg does. Its holder
is the apt process: the first ancestor of the hook that isn't a shell (apt runs hooks through `sh -c`).
A lock left by an apt that died is taken over as stale, as for a transaction. One apt run may run
dpkg several times; each `pre` and `post` pair takes and releases the lock.

- **`apt pre`:** SYNC: a change made before the apt run is a `SECURITY` server commit of its own, never
  mixed with apt's. Then the list of installed packages and versions (`dpkg-query --show`) is saved in
  `/var/lib/gitofish-etc/etc.packages`.
- **`apt post`:** the list is compared with the saved one, and everything that changed in `/etc` is
  committed (§7.5 included: a package's new files get their rules) with the message

  ```text
  apt: installed nginx 1.26.3-3, upgraded openssl 3.5.1-1 → 3.5.4-1, removed apache2
  ```

  and pushed. The developer fetches it like any server commit. With more than three package changes
  (an upgrade), the subject counts them (`apt: upgraded 52 packages`) and the body lists them.
- **A hook never stops apt.** If gitofish fails, it says so on stderr (which apt also logs in
  `/var/log/apt/term.log`) and exits 0, and apt goes on (`|| true` covers a gitofish that can't even
  start): a failed hook must not block security updates. The changes are then recorded by the next SYNC,
  as a `SECURITY` commit.
- **When `pre` failed** (§6.7 E51, E56), `post` finds the lock not held by its apt process: changes by
  hand may be among apt's. It commits with the `SECURITY` message, the package changes in the body, and
  doesn't wait for the lock: busy, it leaves the changes to the next SYNC.
- Other package managers (dnf): later (Q71).

## 7.9 What stays the same

Hardening (§6.2): the git dir's config allowlist, `info/` files, index bits, nested repos, a
missing or emptied tree, stale git locks. The lock (P7). Deploy or reject (P8). Fast-forward only
for developers (P4), rewind for the file owner (P3).

## 7.10 Why not etckeeper

etckeeper does the same job for a server on its own, and the fish version used it. Measured in §91.3,
what it would bring here is either replaced or small:

- **Owners and modes:** `.etckeeper` would be a second source of truth beside `.gitofish.yml`, and
  etckeeper restores it by sourcing it as a root shell script.
- **Attributing package installs:** §7.8, two hooks.
- **The default `.gitignore`:** a list, which the installer writes.
- **Empty directories** (its `mkdir -p` lines): only needed to rebuild `/etc` from nothing, which
  gitofish never does.

Using it would have meant working around it: it needs `/etc/.git` to be a directory, commits with the
git command line from apt and a timer outside gitofish's lock, pushes only with the git command line,
and labels unexplained changes "daily autocommit".

## 7.11 Tests

L2 (`cargo test`, as the current user, without root):
- `.gitofish.yml` with owners: parsing, refusals, an owner refused in a content tree;
- the defaults of a root tree, executable files included;
- the walk of a root tree sets only tracked paths and their directories;
- SYNC appends exact rules for changed modes, and none for a tree that matches its rules;
- adoption's generated `.gitofish.yml` reproduces the tree's modes exactly;
- the checkout's umask.

Owners can't be set without root: L3.

L3 (VM, `ci/vm.fish test-etc`), on a VM with etckeeper in use and one without:
- adoption: without `remove_etckeeper`, the installer stops before changing anything; with it, the
  history is kept, etckeeper removed, the clone equals `/etc`, and applying the generated
  `.gitofish.yml` changes nothing;
- a pushed config change is deployed, with its declared owner and mode; a new file without a rule is
  `0600 root:root`;
- `chmod 0644 /etc/shadow` and a `chown` on the server: a `SECURITY` commit appending their rules;
- a broken `sudoers` and a broken `sshd_config` pushed: rejected, the tree restored, sudo works;
- `apt-get install`: a commit named after the package, pushed; a change made before it: a separate
  `SECURITY` commit; an apt run during a push waits for the lock;
- a content developer can't read or push the etc repo; the content file owner can't reach
  `/var/lib/gitofish-etc`.
