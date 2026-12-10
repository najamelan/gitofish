# 5. Users, ownership and permissions  [agreed, as built]

## 5.1 Principles

- Least privilege everywhere (P5).
- **The runtime user** (php-fpm and so on) is a separate user from the file owner.
  - It MUST NOT be able to write the tree.
  - It MUST NOT be able to read or write the git dir.
  - On directories it gets only `x` (traverse), not `r` (list), unless the application needs
    a listing.
  - On files it gets only what the interpreter needs. **Note:** PHP files are not executed
    through `execve`; php-fpm `open()`s and *reads* them. So the runtime user needs `r` on
    `.php` files, and the `x` bit is irrelevant for them. Rule: the tightest permissions that
    still work.
  - It can write only to declared writable paths, such as a WordPress upload directory.
    These are **not tracked** by git (they are ignored), and nothing in them may be
    executable, including as PHP. This is done by FIX-PERMISSIONS, from the repo's `.gitofish.yml` (Q64).
- Refinement of who owns the git dir (Q9) is deferred until the flow is settled.

## 5.2 What the fish version does (content module)

| Object | Owner:group | Mode | Notes |
|--------|-------------|------|-------|
| `/usr/local/lib/gitolite` (+ the bin symlink) | `root:gitolite` | `0750` recursive | only the gitolite group may run gitolite |
| `/usr/local/lib/gitofish` | `root:gitofish` | `0750` recursive, the dir itself `0751` | its `gitolite/` subdir (hooks, triggers) is `root:gitolite` |
| `/var/log/gitofish.log` | `root:gitofishlog` | `0664` | world-readable "for a vagrant nfs mount" |
| `/etc/sudoers.d/99gitofish` | `root:root` | `0440` | written without `visudo -c` |
| hosting user `gitcontent` | system user, shell `/bin/sh` | home `0700` (Debian 13 default) | groups: `gitolite`, `gitofishlog` |
| bare repos | `gitcontent` | `0700`/`0600` | gitolite `UMASK => 0077` |
| file owner `content` | system user, shell `/bin/sh` | home `0700` (Debian 13 default) | groups: `gitofish`, `gitofishlog` |
| `~content/.ssh/content@<host>` | `content` | `0600` | ecdsa-521, **no passphrase**; registered as gitolite user `content` with `RW+C` on the deploy branch |
| `~content/.ssh/config` | `content` | default | `localhost` with `StrictHostKeyChecking no`, `UserKnownHostsFile /dev/null` |
| `~content/.gitconfig` | `content` | default | identity, `push.default matching` |
| git dir (`~content/repositories/<repo>.git`) and tree (`~content/webroot`) | `content` | **umask `0022`**: dirs `0755`, files `0644` | created by `git clone` as `content` |
| runtime user (php-fpm) | not handled | | |

sudoers (`99gitofish`):

```
Defaults  env_keep += GL_OPTION_GTF_USER          # … and GTF_GITDIR, GTF_TREE, GTF_POST_CHECKOUT,
                                                  # GTF_REMOVE_DOT_GIT, GTF_OPERATION, GL_REPO_BASE, GL_REPO
content    ALL = (root)    NOPASSWD: /root/scripts/permissions.fish ""
gitcontent ALL = (content) NOPASSWD: /usr/local/lib/gitofish/gitofish
gitetc     ALL = (root)    NOPASSWD: /usr/local/lib/gitofish/gitofish
```

The permissions script `/root/scripts/permissions.fish` is deployed by the `scripts` repo of
the **etc** instance. No example of it exists in the repo or its history.

## 5.3 Tightening  [agreed]

All proposals T1–T10 are accepted: **we start with the tightest permissions, and relax a rule
only when a test shows that it breaks something.** The fix and its reason are then recorded
here. T9 is accepted in a reduced form: one file owner for now.

- **T1: The `env_keep` defaults are global.** As written, they apply to *every* `sudo` on the
  machine, by any user. The newer hooks already pass everything as command-line arguments.
  **Proposal:** drop `env_keep` entirely; arguments only.
- **T2: The shared log file.** Mode `0664` lets any local user read it (paths, names of changed
  files), and any member of `gitofishlog` can write forged lines into it. **Proposal:** log to
  the system journal (syslog) instead. Every entry then carries the real uid of its writer,
  no shared writable file is needed, and the `gitofishlog` group goes away.
- **T3: The git dir and the tree are world-readable** (umask `0022`). The runtime user, or
  anyone else, can read the whole history from the git dir, including secrets that were
  removed from the tree long ago. **Proposal:**
  - git dir: `content`, `0700`/`0600`;
  - tree: `content:<runtime group>`, dirs `2750` (setgid, so new files inherit the group),
    files `0640`. gitofish runs git with umask `0027`, so every checkout is right
    immediately.

  `.gitofish.yml` (FIX-PERMISSIONS) then only declares exceptions (upload dirs, secrets). This
  needs the runtime group per repo as a new option. The option is called `GTF_RUNTIME_GROUP`.
- **T4: The tree inside a `0700` home.** On Debian 13, the runtime user cannot reach
  `/home/content/webroot` at all. **Proposal:** trees live outside the file owner's home,
  for example `/srv/<repo>`, with the git dir in a separate root such as
  `/var/lib/gitofish/<repo>.git`. These are only defaults; `GTF_TREE`/`GTF_GITDIR` stay
  configurable.
- **T5: The file owner has a login shell** (`/bin/sh`). It never logs in. `sudo -u content
  cmd` does not use the target user's shell. **Proposal:** `/usr/sbin/nologin` for file
  owners. The hosting user keeps `/bin/sh`, because sshd runs gitolite through it.
- **T6: The file owner's passphrase-less SSH key.** It can rewind the deploy branch, and it
  works from anywhere that can reach sshd. It comes with an ssh config that disables host key
  checking. **Proposal:** remove the key and the SSH hop entirely. The file owner talks to
  gitolite through sudo instead:
  - sudoers: `content ALL=(gitcontent) NOPASSWD: <gitolite-shell> content`;
  - a git remote that runs that command, through `ext::` or a `GIT_SSH_COMMAND` wrapper.

  This is exactly what sshd does today through the `authorized_keys` `command=`. Nothing can
  use it from outside the machine, and there is no key to steal, no ssh config, and no host
  key checking to disable. To verify in the VM. gitolite-shell reads the git command from
  `SSH_ORIGINAL_COMMAND`, so that one variable is passed through, with an `env_keep` scoped to
  this one command.
- **T7: `gitcontent` may run gitofish as `content` with any arguments.** These are
  admin-controlled through gitolite options anyway, so this is acceptable for the content
  instance. **For the etc instance (later), `gitetc` can run gitofish as root with any
  arguments. That makes write access to the etc `gitolite-admin` equivalent to root.** To
  be stated plainly in the docs; no change proposed.
- **T8: A `.gitconfig` for the file owner.** gitofish passes the identity explicitly and
  ignores global config (§6.2). **Proposal:** don't create one.
- **T9: One file owner for all sites.** In fish, every content repo is owned by the same
  `content` user, so one compromised site can write all the others. **Proposal:** allow one
  file owner per repo, or per group of repos, typically matching one php-fpm pool and runtime
  user per site. **Decision:** for now there is a single file owner for all repos of
  the content instance (`content`). Making it configurable per repo comes later. The layout
  below is chosen so that this does not need a redesign.
- **T10: Where the permissions script comes from without the etc module.** **Superseded by
  Q64:** there is no permissions script. The repo's `.gitofish.yml` declares modes, and
  gitofish applies them as the file owner. No sudo rule, nothing in `/etc/gitofish/permissions`.
- **T11: The installer leaves `chmod --recursive 0750` on the gitolite bin symlink.** This
  changes the *target* (`gitolite`) only; harmless. Kept, only noted.

## 5.4 Target layout, content module  [agreed, as built]

Names are the defaults from the configuration. `<repo>` is the gitolite repo name.

**Users and groups**

| Name | Kind | Shell / home | Member of | Purpose |
|------|------|--------------|-----------|---------|
| `gitolite` | group | | | may run gitolite |
| `gitofish` | group | | | may run the gitofish binary |
| `gitcontent` | system user (hosting user) | `/bin/sh`, `/home/gitcontent` `0700` | `gitolite` | runs gitolite, owns the bare repos |
| `content` | system user (file owner) | `/usr/sbin/nologin`, no home | `gitofish`, every `GTF_RUNTIME_GROUP` in use | owns git dirs and trees, runs git in them |
| runtime group (e.g. `www-data`) | existing group | | | read access to a tree; created by the web stack, not by gitofish |

The file owner must be a member of each runtime group, because a user can only give a file
to a group it belongs to (CREATE sets the tree's group as `content`). This membership is
added **automatically**:
- The installer adds `content` to each runtime group in its configuration.
- When a repo added later names a group that `content` is not a member of yet, gitolite's
  **POST_COMPILE trigger** `gitofish-post-compile` (after every push to `gitolite-admin`) runs a
  root helper, `/usr/local/lib/gitofish/join-runtime-group <repo>`, through sudo as the hosting
  user. Not CREATE: a process doesn't gain a group it is added to, only processes started after
  it, so the first deploy could not give the new tree to the group it just joined. This way the
  membership exists before the first push, and `content` has no root command. The helper:
  1. takes only the **repo name**. It reads the repo's `GTF_RUNTIME_GROUP` from gitolite's
     configuration itself, so the group name never comes from `content`;
  2. refuses any group that is not allowed by the **runtime group allowlist** of the
     configuration (exact names and patterns, default `www-data`);
  3. refuses, regardless of the allowlist, gitofish's and gitolite's own groups and any group
     with root-equivalent rights (`root`, `sudo`, `wheel`, `adm`, `shadow`, `disk`, `kmem`,
     `docker`, `lxd`, `libvirt`, `systemd-journal`, …);
  4. runs `usermod --append --groups <group> content`, and logs the change.
- A refusal is shown to the admin in the output of the `gitolite-admin` push, and logged. The
  trigger never fails, because gitolite would then skip the POST_COMPILE triggers after it,
  which include the update of the SSH keys. The first push to that repo then fails (P6): the
  file owner can't give its tree to the group.

The allowlist is a list of exact group names and shell-style glob patterns (`*`, `?`). The
default is `[ www-data, web-* ]`: the Debian web server group, plus one group per site for
php-fpm pools that follow the `web-<site>` naming.

Note: a new group membership only applies to *new* processes of `content`. That is fine,
because every gitofish run starts a fresh `sudo -u content`, after the trigger ran.

**Files and directories**

| Path | Owner:group | Mode | Created by |
|------|-------------|------|------------|
| `/usr/local/lib/gitolite/` | `root:gitolite` | `0750` | installer |
| `/usr/local/lib/gitofish/` | `root:gitofish` | `0751` | installer |
| `/usr/local/lib/gitofish/gitofish` (the binary) | `root:gitofish` | `0750` | installer |
| `/usr/local/lib/gitofish/gitolite/` (triggers, hooks) | `root:gitolite` | `0750` | installer |
| `/etc/sudoers.d/gitofish` | `root:root` | `0440` | installer, checked with `visudo -c` first |
| bare repos under `~gitcontent/repositories/` | `gitcontent` | `0700`/`0600` | gitolite (`UMASK 0077`) |
| `/var/lib/gitofish/` | `content:content` | `0700` | installer |
| git dir `/var/lib/gitofish/<repo>.git` (default `GTF_GITDIR`) | `content:content` | dirs `0750`, files `0640` | CREATE |
| `/srv/gitofish/` | `content:content` | `0711`: others may traverse, but not list | installer |
| tree `/srv/gitofish/<repo>` (recommended `GTF_TREE`) | `content:<runtime group>` | dirs `2750`, files `0640`, executables `0750` | CREATE |

- gitofish runs every git command with **umask `0027`**. Together with the setgid bit on the
  tree's directories, every file that a checkout creates is immediately `content:<runtime
  group> 0640`.
- The git dir gets the same umask. Its group is `content`'s private group, so in practice
  only `content` can read it.
- Upload directories and other exceptions are declared in the repo's `.gitofish.yml` and set
  by gitofish as the file owner (FIX-PERMISSIONS, Q64).

**sudoers** (`/etc/sudoers.d/gitofish`); paths assume the defaults:

```
# The gitolite triggers/hooks run gitofish as the file owner. Arguments only, no env_keep (T1).
#
gitcontent ALL = (content) NOPASSWD: /usr/local/lib/gitofish/gitofish

# The file owner talks to gitolite without SSH (T6). It is the gitolite user `content`.
#
Defaults!/usr/local/lib/gitolite/src/gitolite-shell env_keep += "SSH_ORIGINAL_COMMAND SSH_CONNECTION"
content    ALL = (gitcontent) NOPASSWD: /usr/local/lib/gitolite/src/gitolite-shell content

# Join a runtime group (only groups allowed by the configuration), takes the repo name. Run by
# gitolite's POST_COMPILE trigger. The file owner has no root command.
#
gitcontent ALL = (root) NOPASSWD: /usr/local/lib/gitofish/join-runtime-group *
```

**Logging:** to the system journal with the identifier `gitofish` (T2). There is no log file
and no log group.

**Loop avoidance (Q6):** with T6, the file owner reaches gitolite as the fixed gitolite user
named in its sudo rule (`content`). gitofish recognises its own operations by that name,
which the installer configures. No naming convention between system users and gitolite
users is needed.

**The remote wrapper** (`/usr/local/lib/gitofish/remote`, `root:gitofish 0750`). The
binary's `gitofish://` transport runs it for every connection to gitolite (§2.4), as
`remote <host> <command>`, the way git calls an ssh command. It also works as git's
`core.sshCommand`, which is handy for running git by hand as the file owner. It:
1. runs `cd /` (X-8);
2. sets `SSH_ORIGINAL_COMMAND` to the last argument, and `SSH_CONNECTION` to
   `127.0.0.1 0 127.0.0.1 0` (X-1);
3. runs `exec sudo -n -u gitcontent <gitolite>/src/gitolite-shell content`.

The host part of the remote URL (`gitofish://gitolite/<repo>`) is ignored. Relative submodule
URLs resolve to the same form. Protocol v2 is not used (X-11), so `GIT_PROTOCOL` is not passed
through sudo.

## 5.5 Checked in the VM

T3, T4 and T6 were verified on 2026-12-08 (§91.1). `GTF_REMOVE_DOT_GIT` together with submodules is covered by the L2
tests (`tests/dot_git.rs`), not yet in the VM. The `join-runtime-group` helper and its POST_COMPILE trigger were verified on 2026-12-09 in the
push flow test: a repo added through `gitolite-admin` with a new group gets it before its first
push; a repo with the group `sudo` is refused in the admin's push output, and the SSH keys still
update.
