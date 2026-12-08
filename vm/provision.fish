#!/usr/bin/fish
#
# Bring the box into the state of a freshly rented server. Nothing gitofish specific
# goes here, installing gitofish is the job of the installer.
#
# Any change to a file in vm/ invalidates the `provisioned` snapshot (see ci/vm.fish).
#
# Reused from the fish version (gitofish.shell/provision/provision.sh): timezone, fish as
# interactive shell, nano and the aliases. Not git or etckeeper: installing those is the
# installer's job, a fresh server doesn't have them.
#
set --export DEBIAN_FRONTEND noninteractive

set --local keep_conf -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold

# The bento box doesn't record on which disk grub is installed, so the grub-pc upgrade fails
# in non interactive mode. Tell debconf: the VM has a single disk.
#
set --local disk /dev/( lsblk --nodeps --noheadings --output NAME,TYPE | string match --regex --groups-only '^(\S+)\s+disk$' )[1]

echo "grub-pc grub-pc/install_devices multiselect $disk" | debconf-set-selections ; or exit 1

apt-get update                                     ; or exit 1
apt-get --assume-yes $keep_conf full-upgrade       ; or exit 1
apt-get --assume-yes autoremove --purge            ; or exit 1
apt-get --assume-yes install nano                  ; or exit 1
apt-get clean                                      ; or exit 1

timedatectl set-timezone Europe/Madrid             ; or exit 1

usermod --shell /usr/bin/fish root                 ; or exit 1
usermod --shell /usr/bin/fish vagrant              ; or exit 1

install --mode=644 /tmp/nerd.fish /etc/fish/conf.d/nerd.fish ; or exit 1
rm /tmp/nerd.fish
