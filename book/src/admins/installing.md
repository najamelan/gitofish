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

The binary is `target/x86_64-unknown-linux-musl/release/gitofish`.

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

**The installer runs once.** It refuses to overwrite what it would create; re-running it on an
installed server isn't supported. Add repos and admins later through `gitolite-admin` (next
chapter).

## 4. Check it

```sh
git clone gitcontent@server.example.org:gitolite-admin
git clone gitcontent@server.example.org:website
```

The second clone is empty; the first push to its deploy branch creates the site. See
[Your first deploy](../developers/first-deploy.md).

Point your web server at the tree, `/srv/gitofish/website` by default.
