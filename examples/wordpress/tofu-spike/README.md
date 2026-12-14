# Spike: a rootless libvirt VM with OpenTofu

`main.tf` made a Debian 13 VM in libvirt's session mode (`qemu:///session`, as your own user), with
the dmacvicar/libvirt provider 0.9.9 and OpenTofu 1.13: cloud-init put an ssh key and passwordless
sudo on it, the disk grew to 20 GiB, and passt forwarded 127.0.0.1:2240 to ssh and 127.0.0.1:8090 to
port 80. The VM reached the internet. ssh answered 9 seconds after `tofu apply`.

It expects `debian-13.qcow2` next to it (the genericcloud image, checked against SHA512SUMS) and
`spike-key.pub`, and `TF_VAR_runtime_dir=$XDG_RUNTIME_DIR`.

What it took:

- **the session socket:** the provider dials `libvirt-sock`; session mode's daemon is `virtqemud`, so
  the URI names its socket: `qemu:///session?socket=$XDG_RUNTIME_DIR/libvirt/virtqemud-sock`. The
  provider doesn't start the daemon: `virsh -c qemu:///session version` does, on demand, without any
  service;
- **ACPI:** without `features = { acpi = true }`, libvirt starts the machine with ACPI off;
- **a video device:** without one, the Debian cloud image resets right after GRUB, in a loop;
- **the CPU:** `cpu = { mode = "host-passthrough" }`, in place of libvirt's default `qemu64`.

Only in Claude's sandbox: its hard core-size limit is 0, and libvirt can't raise it for QEMU (a
`max_core = 0` in qemu.conf works around it); and Unix socket paths are limited to 108 bytes, so the
daemon's folders must not be deep.
