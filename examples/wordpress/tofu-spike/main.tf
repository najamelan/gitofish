terraform {
  required_providers {
    libvirt = { source = "dmacvicar/libvirt", version = "~> 0.9" }
  }
}

provider "libvirt" { uri = "qemu:///session?socket=${var.runtime_dir}/libvirt/virtqemud-sock" }

variable "runtime_dir" { type = string }

locals { dir = abspath( path.module ) }

resource "libvirt_pool" "spike" {
  name   = "gitofish-spike"
  type   = "dir"
  target = { path = "${local.dir}/pool" }
  create = { build = true, start = true }
}

resource "libvirt_volume" "base" {
  name   = "debian-13-base.qcow2"
  pool   = libvirt_pool.spike.name
  target = { format = { type = "qcow2" } }
  create = { content = { url = "${local.dir}/debian-13.qcow2" } }
}

resource "libvirt_volume" "disk" {
  name          = "spike.qcow2"
  pool          = libvirt_pool.spike.name
  target        = { format = { type = "qcow2" } }
  capacity      = 20
  capacity_unit = "GiB"
  backing_store = { path = libvirt_volume.base.path, format = { type = "qcow2" } }
}

resource "libvirt_cloudinit_disk" "seed" {
  name      = "spike-seed"
  meta_data = yamlencode( { instance-id = "spike-1", local-hostname = "spike" } )
  user_data = <<-EOT
    #cloud-config
    users:
      - name: admin
        groups: [sudo]
        sudo: "ALL=(ALL) NOPASSWD:ALL"
        shell: /bin/bash
        ssh_authorized_keys: [ "${trimspace( file( "${local.dir}/spike-key.pub" ) )}" ]
  EOT
}

resource "libvirt_volume" "seed" {
  name   = "spike-seed.iso"
  pool   = libvirt_pool.spike.name
  create = { content = { url = libvirt_cloudinit_disk.seed.path } }
}

resource "libvirt_domain" "spike" {
  name        = "gitofish-spike"
  type        = "kvm"
  memory      = 2
  memory_unit = "GiB"
  vcpu        = 2
  running     = true
  cpu         = { mode = "host-passthrough" }
  features    = { acpi = true, apic = {} }

  os = { type = "hvm", type_arch = "x86_64", type_machine = "q35" }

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

    interfaces = [
      {
        model   = { type = "virtio" }
        source  = { user = {} }
        backend = { type = "passt" }
        port_forward = [
          { proto = "tcp", address = "127.0.0.1", ranges = [ { start = 2240, to = 22 } ] },
          { proto = "tcp", address = "127.0.0.1", ranges = [ { start = 8090, to = 80 } ] },
        ]
      },
    ]

    videos  = [ { model = { type = "virtio" } } ]
    serials = [ { log = { file = "${local.dir}/console.log" } } ]
  }
}
