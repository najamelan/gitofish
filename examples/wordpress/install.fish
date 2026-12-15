#!/usr/bin/fish
#
# Installs gitofish on the example's VM, from your machine: run after the VM is provisioned, by Vagrant
# (see Vagrantfile) or by tofu/local/up.fish. Safe to run again.
#
#   install.fish [--vagrant]
#
# 1. with --vagrant: ~/.config/gitofish/ssh/<host>, how to reach the VM, from Vagrant's settings (see
#    ssh.fish). up.fish writes it itself;
# 2. build/gitofish: the static server binary, built from this repository;
# 3. the installer, with server.yml.
#
set --local here  ( realpath ( status dirname ) )
set --local repo  ( realpath $here/../.. )
set --local build $here/build

function die; echo "install.fish: $argv" >&2; exit 1; end

mkdir -p $build; or die "mkdir $build"

cd $here; or die "cd $here"


set --local host ( python3 -I -c 'import sys, yaml; print( yaml.safe_load( open(sys.argv[1]) )["server"]["host"] )' $here/server.yml )
or die "reading server.yml"


# 1. The ssh configuration, from Vagrant.
#
if contains -- --vagrant $argv
	vagrant ssh-config --host $host | fish $here/ssh.fish
	test "$pipestatus" = "0 0"; or exit 1
end


# 2. The binary.
#
cargo build --quiet --release --locked --target x86_64-unknown-linux-musl --manifest-path $repo/Cargo.toml
or die "building gitofish (rustup target add x86_64-unknown-linux-musl, and musl-gcc)"

set --local target ( cargo metadata --format-version 1 --no-deps --manifest-path $repo/Cargo.toml \
	| python3 -I -c 'import json, sys; print( json.load(sys.stdin)["target_directory"] )' )

cp $target/x86_64-unknown-linux-musl/release/gitofish $build/gitofish               ; or die "copying the binary"


# 3. The installer.
#
$repo/installer/gitofish-install.fish $here/server.yml; or die "the installer failed"

echo
echo "Done: gitofish is installed on $host."
