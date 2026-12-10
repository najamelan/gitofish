# Installing

You run the installer **on your own machine**. It reaches the server over ssh and does the work
there with `sudo`.

This chapter is the reference. For a complete walk-through, from a fresh server to a site in the
browser, follow the [tutorial](../tutorial.md).

## Requirements

**On your machine:** fish, python3 with PyYAML, ssh, ssh-keygen and tar. To build the server
binary: Rust and `musl-gcc`.

**The server:** Linux with `apt` (tested) or `dnf`, and an ssh user who may run `sudo` without a
password. The installer installs `git` (at least 2.28), `perl`, `sudo` and `openssh-server`.
The groups your sites run as (`www-data`, …) must already exist: your web stack creates them.

## 1. Build the server binary

gitofish runs on the server as a static binary, so it doesn't depend on the server's C library:

```sh
cargo build --release --target x86_64-unknown-linux-musl
```

The binary is `target/x86_64-unknown-linux-musl/release/gitofish` (under `$CARGO_TARGET_DIR` instead
of `target`, if you set it).

## 2. Write the configuration

Copy `installer/example.yml` and edit it. It documents every key; the
[reference](../reference/installer-configuration.md) summarises them. A minimal configuration:

```yaml
server:
  host: admin@server.example.org

binary: target/x86_64-unknown-linux-musl/release/gitofish

content:
  admins:
    - name: alice
      key:  ~/.ssh/id_ed25519.pub

  repos:
    - name:          website
      runtime_group: www-data
```

Relative paths are relative to the configuration file.

## 3. Run the installer

```sh
installer/gitofish-install.fish my-server.yml
```

It checks the configuration and the keys locally first, before touching the server. Then it
installs gitolite (a pinned, verified version), creates the users and groups, writes the
gitolite configuration with your repos and admins, and installs gitofish.

Without `binary:`, a placeholder is installed that refuses every operation on managed repos, until
you install the real binary.

Add repos and admins later through `gitolite-admin` (next chapter).

## Running it again

Run the same command again to upgrade gitofish (a new `binary:`, a new installer), to add the
module you didn't install the first time (`etc:` or `content:`), or to change the identity of server
commits or `runtime_groups`. See what it would do first:

```sh
installer/gitofish-install.fish --dry-run my-server.yml
```

The installer keeps a record of what it installed, in `/etc/gitofish/installed.yml`, and compares
your configuration with it:

- **Repos and admins** in the configuration are ignored: after the install, they are managed in
  `gitolite-admin`. The installer says so.
- **Users, paths, groups, branches** can't change: they would mean moving data. The installer
  stops, says which, and changes nothing. So does it when the configuration drops a module.
- **Files it wrote** that someone edited since, like a line added to `/etc/sudoers.d/gitofish`:
  it stops and lists them, rather than overwrite your edit. Move the change into a file of your
  own (another file in `sudoers.d`, `gitolite.conf` for gitolite), then put the file back or delete
  it: a missing file is written again.

While it upgrades, pushes and fetches are refused with "gitofish is being upgraded on this server,
try again in a minute". It waits for those that run, for at most 5 minutes. With the etc module,
the installer commits its own changes to `/etc` as `gitofish installer: <version>`: fetch and merge
it like any server commit.

**If a run stops half way** (the connection drops, or a check fails in the middle, like a mode
`gitofish adopt` can't record): fix the cause and run the installer again, with the same
configuration. It finishes what the stopped run started: the record says what that run created, and
the installer takes those users, groups and directories over instead of refusing them. It refuses
whatever else exists already, as on a first install.

## 4. Check it

```sh
git clone gitcontent@server.example.org:gitolite-admin
git clone gitcontent@server.example.org:website
```

The second clone is empty; the first push to its deploy branch creates the site. See
[Your first deploy](../developers/first-deploy.md).

Point your web server at the tree, `/srv/gitofish/website` by default.
