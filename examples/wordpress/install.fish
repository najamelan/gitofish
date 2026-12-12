#!/usr/bin/fish
#
# Installs gitofish on the example's VM, from your machine: run by Vagrant after `vagrant up` and
# `vagrant provision` (see Vagrantfile). Safe to run again.
#
# 1. build/ssh_config: how to reach the VM, for any user: Vagrant's settings, under the name `blog-vm`,
#    with your own key (server.yml's first content admin) after Vagrant's. Include it in ~/.ssh/config to
#    use `blog-vm` with git;
# 2. build/gitofish: the static server binary, built from this repository;
# 3. the installer, with server.yml.
#
set --local here  ( realpath ( status dirname ) )
set --local repo  ( realpath $here/../.. )
set --local build $here/build

function die; echo "install.fish: $argv" >&2; exit 1; end

mkdir -p $build; or die "mkdir $build"

cd $here; or die "cd $here"


# 1. The ssh configuration. Your private key is next to the public one server.yml names.
#
set --local key ( python3 -I -c '
import os, sys, yaml
config = yaml.safe_load( open(sys.argv[1]) )
print( os.path.expanduser( config["content"]["admins"][0]["key"] ) )
' $here/server.yml ); or die "reading server.yml"

set --local private ( string replace --regex '\.pub$' '' -- $key )

test -f $private; or die "no private key next to $key"

vagrant ssh-config --host blog-vm > $build/ssh_config.new                         ; or die "vagrant ssh-config"
echo "  IdentityFile $private"   >> $build/ssh_config.new
mv $build/ssh_config.new $build/ssh_config                                         ; or die "writing $build/ssh_config"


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
echo "Done. To reach the VM as blog-vm, put this line at the top of ~/.ssh/config, once:"
echo
echo "  Include $build/ssh_config"
