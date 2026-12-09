# 8. Checks and actions around a deploy (Q11)  [draft]

A deployed file often does nothing on its own. A new `nginx.conf` takes effect when nginx reloads, a
new `composer.lock` when `composer install` runs. Today the developer has to ssh in for that, which
gitofish is meant to make unnecessary. This section adds commands that a deploy runs.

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
  when a path that changed between `old` and `new` matches one, submodules included. Without
  `when`, it runs on every deploy. On the first deploy (no `old`) every entry runs.
- **`check` and `run`:** a command line, split on spaces, **without a shell**: no pipes, no
  quoting, no variables. A list (`[ systemctl, reload, nginx ]`) for an argument with spaces. The
  program is an absolute path, or is looked for in `/usr/sbin:/usr/bin:/sbin:/bin`.
- **Order:** the entries in the order written; within an entry, `check` before `run`. All checks of
  a deploy run before any action.
- Unknown keys are an error, as everywhere in the file.

Who may declare what, and as which user it runs, differs per module: §8.4.

## 8.3 When they run

**Checks:** in DEPLOY, after FIX-PERMISSIONS and the validators (§7.7), before the deploy branch
moves (P8). In the content module, after FIX-PERMISSIONS. The first that fails stops the others,
restores `old` and rejects the push with its output. After a restore, nothing runs: the files of
`old` are back, and no action ever ran for `new`.

**Actions:** after the deploy is final, in POST_GIT, after its SYNC and **before UNLOCK**: a
second push waits until the actions of the first are done, so two reloads never overlap. DEPLOY
writes the actions it selected to a file next to the repo lock (`<lock>.actions`); POST_GIT runs
them and removes the file. Their output goes to the developer's terminal, each line prefixed with
the entry's name: POST_GIT runs in the developer's ssh session after git has finished, so its stderr
should still reach them (to confirm in the VM, §91).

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

### The content module

Here it is not free. The trees of all sites belong to **one file owner** (T3). A command that runs
as the file owner and runs code from the repo (`composer install` runs the packages' scripts,
`php artisan cache:clear` runs the site) lets the developers of one site write the files of every
other site. Today they can't. And a reload of `php-fpm` needs root. Q74.

## 8.5 How a command runs

- No shell. The working directory is the root of the tree; stdin is `/dev/null`.
- The environment is cleared, then set: `PATH=/usr/sbin:/usr/bin:/sbin:/bin`, `LANG=C.UTF-8`,
  `GITOFISH_REPO`, `GITOFISH_OLD` and `GITOFISH_NEW` (hashes; `GITOFISH_OLD` is empty on the
  first deploy). The umask is `022`, as for apt (§7.8): services write files their readers need.
- **A time limit:** 60 seconds by default, `timeout: <seconds>` per entry. A command still running
  then is killed, with its process group, and counts as failed.
- stdout and stderr are combined. What a check prints reaches the developer only when it fails;
  what an action prints always does. Both go to the journal.

## 8.6 Tests

L2: parsing (`when`, the command split, a list, unknown keys, a relative program not on the fixed
`PATH`), the selection by changed paths (submodules, the first deploy), a failing check restores
`old`, the actions file written by DEPLOY and consumed by POST_GIT, the time limit, the cleared
environment.

L3 (`test-etc`): nginx installed; a pushed `nginx.conf` that fails `nginx -t` is rejected and the
running nginx is untouched; a good one is live after the push, served by the reloaded nginx; a
failing action is shown and the deploy stays.
