# 8. Checks and actions around a deploy (Q11)  [agreed, as built]

A deployed file often does nothing on its own. A new `nginx.conf` takes effect when nginx reloads, a
new `composer.lock` when `composer install` runs. Today the developer has to ssh in for that, which
gitofish is meant to make unnecessary. This section adds commands that a deploy runs, **in the etc
module only** for now (§8.4, Q74).

## 8.1 Two kinds

- **A check** runs before the deploy goes live, like the validators (§7.7): `nginx -t`. If it fails,
  the deploy fails: the tree is restored to `old` and the push is rejected with the check's output.
  A check must not change anything.
- **An action** runs after the deploy is final: `systemctl reload nginx`. The push has succeeded by
  then and can't be undone. If an action fails, the developer sees its output and the journal records
  it, but the deploy stays.

The split follows from the reload: once a service has loaded the new configuration, restoring the
files doesn't take it back. So whatever can refuse a deploy runs first, without side effects, and
whatever has side effects runs only once nothing can refuse it any more.

## 8.2 Declaring them

In `.gitofish.yml`, read from the commit like the permissions (§2.2 FIX-PERMISSIONS), under a new
key `on_deploy`. Each entry has a name, the paths that trigger it, and a check, an action, or both:

```yaml
on_deploy:
  nginx:
    when : [ "nginx/**", "ssl/certs/**" ]
    check: nginx -t
    run  : systemctl reload nginx

  sshd:
    when : [ "ssh/sshd_config", "ssh/sshd_config.d/**" ]
    run  : systemctl reload ssh
```

- **`when`:** patterns as in `permissions` (§2.2), relative to the root of the tree. The entry runs
  when a path that changed between `old` and `new` matches one (a root tree has no submodules,
  §7.2). Without `when`, it runs on every deploy. On the first deploy (no `old`) every path of `new`
  counts as changed: an entry runs if `new` has a path it names, not for nothing.
- **`check` and `run`:** a command line, split on spaces, **without a shell**: no pipes, no
  quoting, no variables. A list (`[ systemctl, reload, nginx ]`) for an argument with spaces. The
  program is an absolute path, or is looked for in `/usr/sbin:/usr/bin:/sbin:/bin`.
- **Order:** the built-in entries (§8.6) first, in their order, then the file's, in the order
  written; within an entry, `check` before `run`. All checks of a deploy run before any action.
- **Built-in entries** (§8.6) come with gitofish. The file replaces one by giving an entry of the
  same name, which keeps the built-in's place in the order, or turns it off with `false`:

  ```yaml
  on_deploy:
    nginx: false
    sshd :
      when: [ "ssh/sshd_config" ]
      run : systemctl reload sshd
  ```
- Unknown keys are an error, as everywhere in the file.

Who may declare what, and as which user it runs, differs per module: §8.4.

## 8.3 When they run

**Checks:** in DEPLOY, after FIX-PERMISSIONS and the validators (§7.7), before the deploy branch
moves (P8). The first that fails stops the others,
restores `old` and rejects the push with its output. After a restore, nothing runs: the files of
`old` are back, and no action ever ran for `new`.

**Actions:** after the deploy is final, in the `reference-transaction` hook's **`committed` state**,
still under the lock: a second push waits until the actions of the first are done, so two reloads
never overlap. Not in POST_GIT, as first built: gitolite skips POST_GIT when git fails, which it does
when the developer presses Ctrl-C, and the actions of a deploy that landed were lost (§6.1 E40,
§91.4). git runs the `committed` state even then. The deploy record (§6.3) says which deploy it was;
it is removed after the actions, so that a crash during them is reported to the admin by the next
operation, never run twice (E37). Their output goes to the developer's terminal, each line prefixed
with the entry's name (git passes a hook's stderr on, as `remote:` lines); once the developer is
gone, the output is lost, and the actions still run.

**Never for server changes:** a `SECURITY` commit, an apt run or an adoption runs no check and no
action. apt runs its packages' own reloads.

**Changes they make:** a check or an action that writes to the tree makes a server commit, like
any other change, and the developer has to merge it. A command that writes files (a cache, a
`vendor/`) should write them to ignored paths.

## 8.4 Who may declare, and as whom

### The etc module

Entries come from `/etc/.gitofish.yml` and run **as root**. Whoever can push to `/etc` is root
already (§7.1): a cron file does the same, a minute later. There is nothing to protect here, and
the convenience is real.

### The content module: not yet (Q74)

`on_deploy` in a content tree fails the deploy: "checks and actions exist only in the etc module".
The trees of all sites belong to **one file owner** (T3). A command that runs as the file owner and
runs code from the repo (`composer install` runs the packages' scripts, `php artisan cache:clear`
runs the site) would let the developers of one site write the files of every other site. Today they
can't. And a reload of `php-fpm` needs root. Content sites build before the push and reload by hand,
until one file owner per site (Q74 (c)) makes it safe.

## 8.5 How a command runs

- No shell. The working directory is the root of the tree; stdin is `/dev/null`.
- The environment is cleared, then set: `PATH=/usr/sbin:/usr/bin:/sbin:/bin`, `LANG=C.UTF-8`,
  `GITOFISH_REPO`, `GITOFISH_OLD` and `GITOFISH_NEW` (hashes; `GITOFISH_OLD` is empty on the
  first deploy). The umask is `022`, as for apt (§7.8): services write files their readers need.
- **A time limit:** 60 seconds by default, `timeout: <seconds>` per entry. A command still running
  then is killed, with its process group, and counts as failed.
- stdout and stderr are combined. What a check prints reaches the developer only when it fails;
  what an action prints always does. Both go to the journal.

## 8.6 Built-in entries  [agreed, as built]

What a Debian server needs after the usual changes to `/etc`, so that nobody has to write it. A
built-in entry is **skipped when what it needs isn't installed**: its programs (on the fixed `PATH`),
and for a service, its unit (known to systemd: `systemctl try-reload-or-restart` fails with
status 5 for an unknown unit, found in the VM). A glob unit (`php*-fpm.service`) matching nothing is fine; it needs its suffix: systemctl adds `.service` to a name, not to a glob, so `php*-fpm` matched nothing, with status 0 (found in the VM: the entry reloaded no PHP-FPM). An entry of the file is never skipped: a missing
program fails it, since that is a typo.

| Name | When | Check | Run |
|---|---|---|---|
| `systemd` | `systemd/**`, `fstab`, `crypttab` | | `systemctl daemon-reload` |
| `sysctl` | `sysctl.conf`, `sysctl.d/**` | | `sysctl --system` |
| `udev` | `udev/rules.d/**` | | `udevadm control --reload` |
| `sshd` | `ssh/sshd_config`, `ssh/sshd_config.d/**` | (the validator, §7.7) | `systemctl try-reload-or-restart ssh` |
| `nginx` | `nginx/**` | `nginx -t` | `systemctl try-reload-or-restart nginx` |
| `apache2` | `apache2/**` | `apache2ctl configtest` | `systemctl try-reload-or-restart apache2` |
| `php-fpm` | `php/*/fpm/**` | `php-fpm<version> --test`, for each version installed | `systemctl try-reload-or-restart php*-fpm.service` |
| `postfix` | `postfix/**` | `postfix check` | `systemctl try-reload-or-restart postfix` |
| `aliases` | `aliases` | | `newaliases` |

- **`systemd` first:** a changed unit file and its service's configuration in one push need the
  daemon-reload before the reload. A changed `fstab` makes new mount units, but mounts nothing: the
  book says to mount by hand.
- **`php-fpm`'s check** tests every PHP-FPM version installed, through `sh`: the program has the
  version in its name (`/usr/sbin/php-fpm8.4`), and the pattern doesn't say which one changed. Without
  it, a pool PHP-FPM can't read went live, and the reload that followed failed: every site down.
- **`try-reload-or-restart`** reloads a service that runs, and leaves one that is stopped alone: a
  push doesn't start what the admin stopped.
- **No check of `fstab`,** though a broken one can stop the next boot. `findmnt --verify` (util-linux
  2.41, found in the VM) refuses too much: a mount point that doesn't exist yet (systemd creates it)
  is an error, so is a device that isn't attached, even with `nofail`; a garbage line is not a parse
  error. The book shows it as an entry to add for those whose `fstab` passes it.
- **Not built in, on purpose:** the network (`network/interfaces`, `netplan/**`,
  `systemd/network/**`) and the firewall (`nftables.conf`, `iptables/**`). Reloading them can cut the
  connection the push came through, and lock everyone out. The book shows how to add such an entry,
  with that warning.
- The validators (§7.7) stay separate: they can't be turned off.

## 8.7 Tests

L2: parsing (`when`, the command split, a list, unknown keys, a relative program not on the fixed
`PATH`, `false`, a replaced built-in keeping its place), `on_deploy` refused in a content tree, the
selection by changed paths (submodules, the first deploy), a built-in skipped when its program is
missing, a failing check restores `old`, the actions run from the deploy's commits, the time limit,
the cleared environment; actions of a deploy whose `committed` state never ran are written down, not
run (`tests/actions.rs`).

L3 (`test-etc`): nginx installed; a pushed `nginx.conf` that fails `nginx -t` is rejected and the
running nginx is untouched; a good one is live after the push, served by the reloaded nginx; a
changed unit file is picked up (daemon-reload); a failing action is shown and the deploy stays; the
output of an action reaches the developer.
