# Tutorial: a WordPress blog with OpenTofu

This chapter sets up the same WordPress server as [the Vagrant tutorial](tutorial-wordpress.md), on a
virtual machine made by [OpenTofu](https://opentofu.org): nginx, PHP-FPM, MariaDB and gitofish, with one
command. The VM runs with libvirt and KVM in libvirt's *session mode*: as your own user, without root,
and without a service running in the background. VirtualBox VMs can keep running next to it.

The steps after the server (the blog, its updates, a theme and plugins, nginx and PHP) are the same as
in the Vagrant tutorial: this chapter sends you there for them.

You need:

- [OpenTofu](https://opentofu.org/docs/intro/install/) 1.8 or later;
- libvirt with QEMU and KVM, and [passt](https://passt.top) (on Arch: `libvirt qemu-base passt`; on
  Debian: `libvirt-daemon qemu-system-x86 passt`), and `/dev/kvm` usable by your user (the `kvm` group
  on most distributions);
- `curl` and `sha512sum`;
- the gitofish repository, and what [building it](admins/installing.md) needs: Rust with the
  `x86_64-unknown-linux-musl` target, `musl-gcc`, fish, python3 with PyYAML;
- **an ssh key** of your own, for example `~/.ssh/id_ed25519.pub`.

## OpenTofu in a few words

OpenTofu is the open-source fork of Terraform, with the same language and commands. You describe the
machines you want in `.tf` files, and tofu works out how to get from what exists to what you described.

- A **provider** is a plugin that talks to one platform: here
  [`dmacvicar/libvirt`](https://search.opentofu.org/provider/dmacvicar/libvirt/latest). `tofu init`
  downloads it into `.terraform/`, and records its exact version in `.terraform.lock.hcl`, which is
  committed, so everyone gets the same one.
- A **resource** is one thing the provider makes: a disk, a VM. A resource can use another one's
  attributes, `libvirt_volume.disk.name` for example: tofu makes them in that order.
- **Variables** are a configuration's inputs. tofu reads them from `-var name=value`, from
  `TF_VAR_name` in the environment, and from the `*.auto.tfvars` files next to the configuration.
  **Outputs** are what it gives back: `tofu output` shows them.
- The **state**, in `terraform.tfstate`, records what tofu made, so that it can change or destroy
  exactly that. It is on your machine only, and not committed.
- The cycle: `tofu plan` shows what would change, without changing anything; `tofu apply` shows the
  plan, asks, then does it; `tofu destroy` removes everything in the state. Change a `.tf` file and
  apply again: only the difference is changed.

tofu makes machines, it doesn't set them up: what runs on the VM is the example's own scripts, over
ssh, as on any server.

## What is in the example

The files of [`examples/wordpress/`](https://github.com/najamelan/gitofish/tree/dev/examples/wordpress)
that the Vagrant tutorial describes, `server.yml`, `provision.fish`, `etc/`, `install.fish` and
`blog/`, are the same here. The OpenTofu ones are in `tofu/local/`:

| File | What it does |
|---|---|
| `tofu/local/main.tf` | the VM: Debian 13, 2 CPUs, 2 GiB of memory, a 20 GiB disk, your key, the web server's ports forwarded to your machine |
| `tofu/local/up.fish` | makes the VM and sets it up: what `vagrant up` does |
| `tofu/local/down.fish` | removes the VM and its disks: what `vagrant destroy` does |
| `ssh.fish` | writes the VM's ssh settings, for `up.fish` (and for `install.fish`, with Vagrant) |

`main.tf` reads `server.yml` itself (`yamldecode( file( … ) )`): the VM is named after `server.host`,
and its user `admin` gets your key, the first content admin's.

## Step 1: your name and key

The same as [step 1 of the Vagrant tutorial](tutorial-wordpress.md#step-1-your-name-and-key): set your
host name and key in `examples/wordpress/server.yml`, and put this line at the top of `~/.ssh/config`,
before any `Host` line:

```text
Include ~/.config/gitofish/ssh/*
```

`up.fish` writes `~/.config/gitofish/ssh/blog-vm` there: the VM is on `127.0.0.1`, port 2222, user
`admin`, with your key and `ProxyCommand none`. Each new VM has new host keys, so, as with Vagrant, the
entry doesn't check them: it is a machine on your own computer, reached on `127.0.0.1` only.

## Step 2: the server

```sh
cd examples/wordpress/tofu/local
./up.fish
```

`up.fish`:

1. downloads the Debian 13 cloud image, once, into `~/.cache/gitofish/`, and checks it against
   Debian's checksums. Delete the file to get a newer one;
2. starts libvirt's session daemon, if it isn't running: `virsh --connect qemu:///session version`
   starts it, and it stops on its own when it has been idle for a while. The provider connects to it,
   but can't start it;
3. writes `local.auto.tfvars`, this machine's paths, and runs `tofu init` the first time, then
   `tofu apply`. Read the plan it shows: what it will make, and the values it knows only once it is
   made (`(known after apply)`). Answer `yes`;
4. writes the VM's ssh settings, and waits until the VM answers ssh, and its first-boot setup,
   cloud-init, is done;
5. copies `etc/` to the VM and runs `provision.fish` there as root, as Vagrant does;
6. runs `install.fish`: it builds gitofish and installs it.

The VM's files are in `~/.local/share/gitofish/vms/blog-vm/`: its disks in `disks/`, its console's
output in `console.log`, handy when it doesn't boot. Check:

```sh
ssh gitcontent@blog-vm info
```

The site is at `http://localhost:8080/`. The ports are on `127.0.0.1`: ssh on 2222, HTTP on 8080,
HTTPS on 8443. If one is taken on your machine, `tofu apply` fails: choose others in
`local.auto.tfvars`, for example `ssh_port = 2223`, and run `./up.fish` again.

The VM has 2 GiB of memory and 2 CPUs. To try a small server, the size of DigitalOcean's smallest
droplet: `./up.fish -var memory=512 -var cpus=1`.

Port 2222 forwards to the VM's sshd, on 22, or on `server.sshd_port` if `server.yml` sets one. That
setting is the server's port, not your machine's: cloud-init sets it at the first boot, before `up.fish`
connects, and `provision.fish` opens it in the firewall. Changing it later means a new VM, or the etc
repo (sshd's `sshd_config.d/10-hardening.conf` and `nftables.conf`) and `tofu apply`, for the forward.

If `up.fish` stops because libvirt's daemon "can't make core files": the shell it was started from
limits core files (under `sudo`, for example), and libvirt can't then raise QEMU's limit to unlimited,
its default. `up.fish` shows the line that tells libvirt to make none, `max_core = 0` in
`~/.config/libvirt/qemu.conf`, and the daemon to stop, so that it reads it.

`up.fish` is safe to run again. tofu compares `main.tf` with its state and changes nothing if they
agree, and `provision.fish` and the installer leave alone what is set up.

## Looking around with tofu

In `tofu/local/`, after `up.fish`, tofu works by hand too:

```sh
tofu state list      # what tofu made: the pool, the volumes, the cloud-init disk, the VM
tofu state show libvirt_domain.vm
tofu output          # the VM's ssh host, port and user, and the site's address
tofu plan            # "No changes": the VM is as main.tf describes it
```

Change something in `main.tf`, the memory for example (`memory = 4`), and `tofu plan` shows what it
would do: here, change the VM in place. A change that libvirt can't make on an existing VM shows as
`must be replaced`: tofu destroys the VM and makes a new one, so read the plan before `apply`.

If libvirt's daemon stopped in the meantime, tofu can't connect: `virsh --connect qemu:///session
version` starts it again.

## Step 3 and after: the blog

From here, follow the Vagrant tutorial: [step 3, the blog](tutorial-wordpress.md#step-3-the-blog), then
updates, a theme and plugins, nginx and PHP. Everything happens in git, through `blog-vm`, the same as
with Vagrant.

HTTPS needs a server the internet reaches under its name: not a VM on your machine. See [step
7](tutorial-wordpress.md#step-7-https).

## Starting over

```sh
./down.fish
./up.fish
```

`down.fish` runs `tofu destroy`: tofu shows what it will remove, and asks. Then it removes the VM's
folder. The Debian image stays in
`~/.cache/gitofish/`, so a new VM is ready in about a minute plus the provisioning. Push the blog again
(`git push origin deploy`): the server's repo is empty, so the push is its first deploy. The etc repo
is the new server's own, with a new history: to have a change of yours in every new server, put it in
the example's `etc/` too.
