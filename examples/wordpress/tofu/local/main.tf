# The example's server as a VM on your machine, made by OpenTofu: see the gitofish book, "Tutorial: a
# WordPress blog with OpenTofu". Run ./up.fish, not tofu directly: it downloads the Debian image once,
# starts libvirt, runs `tofu apply`, then provisions the VM and installs gitofish. ./down.fish removes it.
#
# The VM runs in libvirt's session mode: as your own user, without root and without a service. Its files
# are in ~/.local/share/gitofish/vms/<server.host>/: its disks in disks/, its console's output in
# console.log.


# The providers this configuration needs: `tofu init` downloads them into .terraform/, and records the
# exact versions in .terraform.lock.hcl, which is committed: everyone gets the same ones.
#
terraform {
  required_version = ">= 1.8"

  required_providers {
    libvirt = { source = "dmacvicar/libvirt", version = "~> 0.9.9" }
  }
}


# ---- Inputs -------------------------------------------------------------------------------------------
#
# up.fish writes the first three in local.auto.tfvars, which tofu reads on its own: so `tofu plan` and
# `tofu destroy` work by hand too. The ports can be changed there, or with `-var ssh_port=2223`.
#
variable "runtime_dir" {
  description = "$XDG_RUNTIME_DIR: libvirt's session sockets are in it."
  type        = string
}

variable "data_dir" {
  description = "Where the VM's disks go."
  type        = string
}

variable "image" {
  description = "The Debian 13 cloud image, downloaded by up.fish."
  type        = string
}

variable "ssh_port"   { default = 2222 }
variable "http_port"  { default = 8080 }
variable "https_port" { default = 8443 }

# The VM's size: 2 GiB and 2 CPUs by default. `-var memory=512 -var cpus=1` makes it the size of
# DigitalOcean's smallest droplet, to try a small server.
#
variable "memory" { default = 2048 }   # MiB
variable "cpus"   { default = 2    }


# What server.yml says, the same file the installer reads: the VM's name is server.host, and its admin
# user gets your key, the first content admin's.
#
locals {
  settings = yamldecode( file( "${path.module}/../../server.yml" ) )

  name      = local.settings.server.host
  host_name = local.settings.server.host_name
  key       = trimspace( file( pathexpand( local.settings.content.admins[0].key ) ) )
  vm_dir    = "${var.data_dir}/${local.name}"

  # The port sshd listens on in the VM; var.ssh_port, on your machine, forwards to it.
  #
  sshd_port = try( local.settings.server.sshd_port, 22 )

  # The site: the first repo that is deployed. Its name names the nginx site, the PHP pool and the
  # database; PHP runs as its runtime group. provision.fish gets these.
  #
  site  = [ for r in local.settings.content.repos : r if try( r.deploy, true ) ][0]
  trees = try( local.settings.paths.trees, "/srv/gitofish" )
  tree  = try( local.site.tree, "${local.trees}/${local.site.name}" )
}


# ---- Libvirt ------------------------------------------------------------------------------------------
#
# Session mode's daemon is virtqemud. The provider dials its socket, but doesn't start it: up.fish does.
#
provider "libvirt" {
  uri = "qemu:///session?socket=${var.runtime_dir}/libvirt/virtqemud-sock"
}


# A storage pool: a folder where libvirt keeps the VM's disks. Only libvirt's volumes go in it: libvirt
# can't remove a pool's folder that holds anything else.
#
resource "libvirt_pool" "vm" {
  name   = "gitofish-${local.name}"
  type   = "dir"
  target = { path = "${local.vm_dir}/disks" }
  create = { build = true, start = true }
}


# The Debian image, copied into the pool, and the VM's own disk on top of it: a qcow2 overlay holds only
# what the VM changes, and grows up to 20 GiB. The image itself is never written to.
#
resource "libvirt_volume" "base" {
  name   = "debian-13.qcow2"
  pool   = libvirt_pool.vm.name
  target = { format = { type = "qcow2" } }
  create = { content = { url = var.image } }
}

resource "libvirt_volume" "disk" {
  name          = "${local.name}.qcow2"
  pool          = libvirt_pool.vm.name
  target        = { format = { type = "qcow2" } }
  capacity      = 20
  capacity_unit = "GiB"
  backing_store = { path = libvirt_volume.base.path, format = { type = "qcow2" } }
}


# cloud-init: Debian's first-boot setup reads this from a small disk. It names the machine, creates the
# admin user with your key and passwordless sudo (the installer needs `sudo -n`), and installs fish, for
# provision.fish.
#
# sshd listens on server.yml's server.sshd_port from the first boot: up.fish's first connection already
# uses it, and provision.fish writes it in sshd's hardening.
#
# sshd's penalties are off: sshd shuts out for a while an address whose connections fail, and through
# passt, every connection comes from the same address. up.fish's tries while the VM boots would lock
# everyone out ("Not allowed at this time"). The VM is reached from 127.0.0.1 only.
#
resource "libvirt_cloudinit_disk" "seed" {
  name      = "${local.name}-seed"
  meta_data = yamlencode( { instance-id = local.name, local-hostname = split( ".", local.host_name )[0] } )

  user_data = join( "\n", [ "#cloud-config", yamlencode( {
    ssh_pwauth  = false
    packages    = [ "fish" ]
    write_files = [ {
      path    = "/etc/ssh/sshd_config.d/local-vm.conf"
      content = "Port ${local.sshd_port}\nPerSourcePenalties no\n"
    } ]
    users = [ {
      name                = "admin"
      groups              = [ "sudo" ]
      sudo                = "ALL=(ALL) NOPASSWD:ALL"
      shell               = "/bin/bash"
      ssh_authorized_keys = [ local.key ]
    } ]
  } ) ] )
}

resource "libvirt_volume" "seed" {
  name   = "seed.iso"
  pool   = libvirt_pool.vm.name
  create = { content = { url = libvirt_cloudinit_disk.seed.path } }
}


# ---- The VM -------------------------------------------------------------------------------------------
#
resource "libvirt_domain" "vm" {
  name        = local.name
  type        = "kvm"
  memory      = var.memory
  memory_unit = "MiB"
  vcpu        = var.cpus
  running     = true

  # The host's CPU, not libvirt's default (qemu64). ACPI, so that the VM shuts down when asked.
  #
  cpu      = { mode = "host-passthrough" }
  features = { acpi = true, apic = {} }
  os       = { type = "hvm", type_arch = "x86_64", type_machine = "q35" }

  devices = {
    disks = [
      {
        source = { volume = { pool = libvirt_volume.disk.pool, volume = libvirt_volume.disk.name } }
        target = { dev = "vda", bus = "virtio" }
        driver = { type = "qcow2" }
      },
      {
        device = "cdrom"
        source = { volume = { pool = libvirt_volume.seed.pool, volume = libvirt_volume.seed.name } }
        target = { dev = "sda", bus = "sata" }
      },
    ]

    # The network, through passt, as your user: the VM reaches the internet, and your machine reaches
    # the VM on these ports of 127.0.0.1 only.
    #
    interfaces = [
      {
        model   = { type = "virtio" }
        source  = { user = {} }
        backend = { type = "passt" }
        port_forward = [
          { proto = "tcp", address = "127.0.0.1", ranges = [ { start = var.ssh_port  , to = local.sshd_port } ] },
          { proto = "tcp", address = "127.0.0.1", ranges = [ { start = var.http_port , to = 80  } ] },
          { proto = "tcp", address = "127.0.0.1", ranges = [ { start = var.https_port, to = 443 } ] },
        ]
      },
    ]

    # The Debian cloud image resets right after GRUB on a machine without a video device.
    #
    videos  = [ { model = { type = "virtio" } } ]
    serials = [ { log = { file = "${local.vm_dir}/console.log" } } ]
  }
}


# ---- Outputs ------------------------------------------------------------------------------------------
#
# What up.fish needs to reach the VM: `tofu output` shows them.
#
output "host"     { value = local.name }
output "ssh_port" { value = var.ssh_port }
output "ssh_user" { value = "admin" }
output "url"      { value = "http://localhost:${var.http_port}/" }
output "files"    { value = local.vm_dir }

output "provision" {
  value = [ "--sshd-port=${local.sshd_port}", local.host_name, local.site.name, local.site.runtime_group, local.tree ]
}
