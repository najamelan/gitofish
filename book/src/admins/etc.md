# `/etc` in git

With the **etc module**, `/etc` is a git repo like a site: you clone it, change a configuration file,
push, and the push puts it live, with its owner and mode. Changes made on the server, by hand or by a
package install, come back to you as commits.

> **Whoever can push to `/etc` is root on the server.** A pushed `sudoers` or `cron.d` file is live
> the moment the push succeeds. Make only the server's root admins admins of the etc instance.

## Installing it

Add an `etc` section to the [installer configuration](../reference/installer-configuration.md), at
the first install or later: run the installer again and it adds the module
([Running it again](installing.md#running-it-again)). It needs the gitofish binary (`binary:`). With
the tutorial's `server.yml`, that is:

```yaml
etc:
  admins:
    - name: alice
      key:  ~/.ssh/id_ed25519.pub
```

The etc module is a gitolite instance of its own, with its own hosting user, `gitetc`, and its own
`gitolite-admin`. Its only repo is `etc`. gitofish runs as root for it.

The installer **adopts `/etc` as it is**: the first commit you clone is the server's `/etc`, and its
`.gitofish.yml` describes the owner and mode of every file: one line for each file or folder that isn't
`0600 root:root` (`0700` for an executable or a folder). That is most of `/etc`, so the list is long:
replace lines with patterns as you like. The installer
checks that these rules reproduce `/etc` exactly before it commits anything.

What is not committed, in `/etc/.gitignore`:

- the server's **private keys**: `ssh/ssh_host_*_key`, `ssl/private/`, and those of Let's Encrypt
  (`letsencrypt/accounts/`, `letsencrypt/keys/`, `letsencrypt/archive/*/privkey*.pem`). A copy would
  let anyone impersonate the server. The installer adds these lines to an existing `.gitignore` too.
  Certificates are public, and stay tracked: a renewal shows up as a server change;
- files that are generated or change on their own (`mtab`, `ld.so.cache`, `adjtime`, `*.dpkg-old`, …),
  if `/etc` had no `.gitignore`.

`shadow` *is* committed: a new account or a changed password hash is exactly what you want to see.

### A server with etckeeper

etckeeper also keeps `/etc` in git, and would commit behind gitofish's back. The installer removes it,
keeping its history as the history of the `etc` repo, **only if you say so**:

```yaml
etc:
  remove_etckeeper: true
```

Without it, the installer stops before changing anything, and says so.

**The history keeps what etckeeper committed,** private keys included: etckeeper commits everything.
The adoption commit removes them from the repo, but every clone still gets them in the older commits.
The installer warns when it finds them. To remove paths from every commit of that history, list them:

```yaml
etc:
  remove_etckeeper: true
  scrub_history:
    - ssh/ssh_host_*_key
    - ssl/private/
```

The installer rewrites the history before anyone clones it, and adds the paths to `/etc/.gitignore`.
Without it, the keys are in every clone: anyone who can clone `etc` is a server admin who can read them
anyway, but each clone is a copy off the server. To deal with that after the installation, don't rewrite
the history: generate new host keys, and the old ones are worthless.

## Working with `/etc`

Clone it **into a folder only you can read**: every clone holds the password hashes of `shadow` and
the passwords in configuration files.

```bash
umask 077
git clone --origin live gitetc@server.example.org:etc server-etc
```

Then work as with a site: change, commit, `git push live deploy`:

```bash
cd server-etc
echo "This is server.example.org. Its /etc is in git: clone gitetc@server.example.org:etc" > motd
git add motd
git commit --quiet -m "motd: say where /etc lives"
git push live deploy
```

The new `motd` is live when the push returns, with the owner and mode its rule says. See
[Permissions](../developers/permissions.md#in-etc-owners-too) for owners and modes: a new file
without a rule is `0600 root:root`.

### What a push can't break

Before a deploy goes live, gitofish checks:

- `sudoers` and its includes, with `visudo --check`;
- `ssh/sshd_config` and its includes, with `sshd -t`.

If either fails, the push is rejected with the validator's message, and `/etc` is left as it was.
gitofish can't catch everything that locks people out: a wrong `authorized_keys`, a firewall rule, a
broken PAM configuration. Push those with care, and keep a second session open.

During the check, the new files are live for a moment. If the server crashes just then, the broken
file can stay live: see [Locked out after a crash](troubleshooting.md#locked-out-after-a-crash-during-an-etc-deploy).

### Reloads, and your own checks

After a push, gitofish reloads what the push changed, for the usual services:

| Entry | When these change | Check first | Then |
|---|---|---|---|
| `systemd` | `systemd/**`, `fstab`, `crypttab` | | `systemctl daemon-reload` |
| `sysctl` | `sysctl.conf`, `sysctl.d/**` | | `sysctl --system` |
| `udev` | `udev/rules.d/**` | | `udevadm control --reload` |
| `sshd` | `ssh/sshd_config`, `ssh/sshd_config.d/**` | (always: `sshd -t`) | reload `ssh` |
| `nginx` | `nginx/**` | `nginx -t` | reload `nginx` |
| `apache2` | `apache2/**` | `apache2ctl configtest` | reload `apache2` |
| `php-fpm` | `php/*/fpm/**` | `php-fpm<version> --test`, for each version installed | reload `php*-fpm.service` |
| `postfix` | `postfix/**` | `postfix check` | reload `postfix` |
| `aliases` | `aliases` | | `newaliases` |

An entry whose program or service isn't installed does nothing. A service that is stopped stays
stopped. A changed `fstab` gets you new mount units, but mounts nothing: run `mount` yourself.

- **A check** runs before the push goes live. If it fails, the push is rejected with its output, and
  `/etc` is left as it was.
- **The reload** runs after the push has succeeded. You see its output in your terminal. If it fails,
  the push stays: fix it with another push, or on the server.

Change them, or add your own, in `/etc/.gitofish.yml`:

```yaml
on_deploy:
  nginx: false                 # turn a built-in entry off

  postfix:                     # replace one, by its name
    when : [ "postfix/**" ]
    check: postfix check
    run  : postfix reload

  bind:                        # your own
    when   : [ "bind/**" ]
    check  : named-checkconf
    run    : systemctl reload named
    timeout: 120               # seconds, 60 by default
```

- **`when`** takes patterns like `permissions` does. Without it, the entry runs at every push.
- **`check` and `run`** are a command, split on spaces, **without a shell**: no pipes, no quotes, no
  `$VARIABLES`. Write `[ sh, -c, "…" ]` when you need one. Programs are found in
  `/usr/sbin:/usr/bin:/sbin:/bin`. A program that doesn't exist fails the entry.
- They run as root, in `/etc`, with an empty environment but `PATH`, `LANG`, `GITOFISH_REPO`,
  `GITOFISH_OLD` and `GITOFISH_NEW` (the commits before and after the push).

The network and the firewall have no built-in entry, on purpose: reloading them can cut the
connection your push came through, and lock everyone out. If you add one, keep a second session open
when you push, and a console at hand (your provider's, or the VM's). For nftables:

```yaml
on_deploy:
  nftables:
    when : [ nftables.conf ]
    check: nft --check --file /etc/nftables.conf
    run  : systemctl reload nftables
```

The check catches a rule nftables can't read, not one that shuts you out: the connections that are
open stay up if the rules accept `ct state established`, but a new one may not get in.

### Package installs

The installer adds apt hooks (`/etc/apt/apt.conf.d/05gitofish`). After every `apt-get` run that
changed `/etc`, there is a commit named after the packages:

```text
apt: installed screen 4.9.1-3, upgraded openssl 3.5.1-1 → 3.5.4-1
```

A change made by hand before the apt run gets a `SECURITY` commit of its own first, so the two never
mix. Fetch and merge them like any server commit.

While apt runs, a push to `/etc` waits, and the other way round. If the hook fails, apt goes on: the
changes are then recorded by the next fetch or push, as a `SECURITY` commit. So are those of an apt run
that was killed, and of `dpkg -i`, which runs no apt hook. If only the hook before dpkg failed, the
commit after it is a `SECURITY` commit too, with the package changes in its message: a change by hand
may be in it.

## The files

| Path | Owner | What |
|---|---|---|
| `/home/gitetc/repositories/etc.git` | `gitetc` | the bare repo |
| `/var/lib/gitofish-etc/etc.git` | root, `0700` | the git dir of `/etc` |
| `/var/lib/gitofish-etc/etc.lock`, `etc.packages` | root | the repo lock, the package list of the last apt run |
| `/etc/.git` | root, `0600` | a link to the git dir |
| `/etc/gitofish/etc.yml` | root, `0600` | gitofish's configuration for this instance |
| `/etc/sudoers.d/gitofish-etc` | root | `gitetc` may run gitofish as root, with that configuration only |
| `/usr/local/lib/gitofish/gitolite-etc/`, `remote-etc` | root | the instance's gitolite triggers and hook, and its way to gitolite |
