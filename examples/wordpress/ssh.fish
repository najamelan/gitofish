#!/usr/bin/fish
#
# Writes ~/.config/gitofish/ssh/<server.host>: how to reach the example's VM, for any user. Run by
# install.fish (Vagrant) and tofu/local/up.fish (OpenTofu), with the VM's entry on stdin:
#
#   vagrant ssh-config --host <server.host> | ssh.fish
#
# It adds your own key (server.yml's first content admin's), only it, and no proxy: the VM is on localhost,
# whatever ~/.ssh/config says for other hosts. ~/.ssh/config must include the file: the installer, git
# and ssh all reach the VM through it.
#
set --local here ( realpath ( status dirname ) )

set --local config_home $XDG_CONFIG_HOME
test -n "$config_home"; or set config_home $HOME/.config

function die; echo "ssh.fish: $argv" >&2; exit 1; end


# server.yml: the VM's ssh host, and your public key (the first content admin's).
#
set --local settings ( python3 -I -c '
import os, sys, yaml
config = yaml.safe_load( open(sys.argv[1]) )
print( config["server"]["host"] )
print( os.path.expanduser( config["content"]["admins"][0]["key"] ) )
' $here/server.yml ); or die "reading server.yml"

set --local host $settings[1]
set --local key  $settings[2]

string match --quiet --regex '^[A-Za-z0-9][A-Za-z0-9._-]*$' -- $host; or die "server.host: '$host' is not a host name"

set --local ssh_dir    $config_home/gitofish/ssh
set --local ssh_config $ssh_dir/$host

mkdir -p -m 0700 $ssh_dir; or die "mkdir $ssh_dir"


# Your private key is next to the public one server.yml names.
#
set --local private ( string replace --regex '\.pub$' '' -- $key )

test -f $private; or die "no private key next to $key"

cat                               > $ssh_config.new  ; or die "writing $ssh_config"
echo "  IdentityFile $private"   >> $ssh_config.new
echo "  IdentitiesOnly yes"      >> $ssh_config.new  # not first the agent's keys: sshd stops after 6
echo "  ProxyCommand none"       >> $ssh_config.new  # over a `Host *` proxy below
mv $ssh_config.new $ssh_config                       ; or die "writing $ssh_config"


# ~/.ssh/config includes it: then ssh sees this VM's port.
#
set --local port ( string match --regex --groups-only '^\s*Port\s+(\d+)' < $ssh_config )

if not ssh -G $host 2>/dev/null | string match --quiet -- "port $port"
	echo "ssh.fish: ssh doesn't reach $host through $ssh_config." >&2
	echo "Put this line at the top of ~/.ssh/config, before any Host line, then run `vagrant provision` (Vagrant) or tofu/local/up.fish (OpenTofu) again:" >&2
	echo >&2
	echo "  Include "( string replace --regex "^$HOME/" '~/' -- $ssh_dir )'/*' >&2
	exit 1
end
