#!/usr/bin/fish
#
# Installs gitofish on the example's VM, from your machine: run by Vagrant after `vagrant up` and
# `vagrant provision` (see Vagrantfile). Safe to run again.
#
# 1. ~/.config/gitofish/ssh/blog-vm: how to reach the VM, for any user: Vagrant's settings, under the
#    name `blog-vm`, with your own key (server.yml's first content admin) after Vagrant's, and no proxy:
#    the VM is on localhost, whatever ~/.ssh/config says for other hosts. ~/.ssh/config must include
#    it: the installer, git and ssh all reach `blog-vm` through it;
# 2. build/gitofish: the static server binary, built from this repository;
# 3. the installer, with server.yml.
#
set --local here  ( realpath ( status dirname ) )
set --local repo  ( realpath $here/../.. )
set --local build $here/build

set --local config_home $XDG_CONFIG_HOME
test -n "$config_home"; or set config_home $HOME/.config

set --local ssh_dir    $config_home/gitofish/ssh
set --local ssh_config $ssh_dir/blog-vm

function die; echo "install.fish: $argv" >&2; exit 1; end

mkdir -p $build; or die "mkdir $build"
mkdir -p -m 0700 $ssh_dir; or die "mkdir $ssh_dir"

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

vagrant ssh-config --host blog-vm > $ssh_config.new  ; or die "vagrant ssh-config"
echo "  IdentityFile $private"    >> $ssh_config.new
echo "  ProxyCommand none"        >> $ssh_config.new  # over a `Host *` proxy below
mv $ssh_config.new $ssh_config                        ; or die "writing $ssh_config"

# ~/.ssh/config includes it: then ssh sees the port Vagrant gave this VM.
#
set --local port ( string match --regex --groups-only '^\s*Port\s+(\d+)' < $ssh_config )

if not ssh -G blog-vm 2>/dev/null | string match --quiet -- "port $port"
	echo "install.fish: ssh doesn't reach blog-vm through $ssh_config." >&2
	echo "Put this line at the top of ~/.ssh/config, before any Host line, then run `vagrant provision`:" >&2
	echo >&2
	echo "  Include "( string replace --regex "^$HOME/" '~/' -- $ssh_config ) >&2
	exit 1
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
echo "Done: gitofish is installed on blog-vm."
