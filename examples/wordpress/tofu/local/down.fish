#!/usr/bin/fish
#
# Removes the example's VM and its files: tofu destroy, after starting libvirt's session daemon, which
# the provider can't do. The Debian image stays in ~/.cache/gitofish/, for the next up.fish.
#
#   down.fish [<tofu destroy options>]
#
set --local here ( realpath ( status dirname ) )

function die; echo "down.fish: $argv" >&2; exit 1; end

virsh --connect qemu:///session version > /dev/null; or die "libvirt's session daemon doesn't start"

# The VM's folder: tofu made its disks, libvirt wrote its console's output next to them.
#
set --local files ( tofu -chdir=$here output -raw files 2> /dev/null )

tofu -chdir=$here destroy $argv; or die "tofu destroy"

test -n "$files"; and rm -f $files/console.log; and rmdir $files 2> /dev/null
true
