#!/usr/bin/fish
#
# The example's server on your machine, with OpenTofu and libvirt: see the gitofish book, "Tutorial: a
# WordPress blog with OpenTofu". Safe to run again: tofu only changes what differs from main.tf.
#
#   up.fish [<tofu apply options>]    e.g. up.fish -auto-approve
#
# 1. downloads the Debian 13 cloud image once, into ~/.cache/gitofish/, checked against Debian's sums;
# 2. starts libvirt's session daemon, which runs VMs as your user;
# 3. tofu apply: makes the VM, as main.tf describes it;
# 4. ~/.config/gitofish/ssh/<server.host>: how to reach the VM (see ../../ssh.fish);
# 5. provision.fish on the VM, as root: nginx, PHP-FPM, MariaDB, the site's user and database;
# 6. install.fish: builds gitofish and runs its installer with server.yml.
#
set --local here    ( realpath ( status dirname ) )
set --local example ( realpath $here/../.. )

function die; echo "up.fish: $argv" >&2; exit 1; end

for cmd in tofu virsh curl sha512sum
	command -q $cmd; or die "$cmd is missing: see the tutorial's requirements"
end

test -n "$XDG_RUNTIME_DIR"; or die "XDG_RUNTIME_DIR isn't set: libvirt's session mode needs it"

set --local cache $XDG_CACHE_HOME
test -n "$cache"; or set cache $HOME/.cache

set --local data $XDG_DATA_HOME
test -n "$data"; or set data $HOME/.local/share


# 1. The image. Debian's "latest" changes with each point release: delete the file to get the new one.
#    A VM keeps the copy it was made from.
#
set --local images https://cloud.debian.org/images/cloud/trixie/latest
set --local file   debian-13-genericcloud-amd64.qcow2
set --local image  $cache/gitofish/$file

if not test -f $image

	mkdir -p $cache/gitofish; or die "mkdir $cache/gitofish"

	echo "up.fish: downloading $images/$file"
	curl --fail --location --progress-bar --output $image.new $images/$file  ; or die "downloading the image"

	set --local sum ( curl --fail --silent --location $images/SHA512SUMS | string match --regex --groups-only "^([0-9a-f]{128})  $file\$" )
	test -n "$sum"; or die "no checksum for $file in $images/SHA512SUMS"

	echo "$sum  $image.new" | sha512sum --check --quiet                    ; or die "the image's checksum doesn't match"
	mv $image.new $image                                                     ; or die "writing $image"
end


# 2. libvirt. virsh starts the session daemon if it isn't running; it stops on its own when idle.
#
virsh --connect qemu:///session version > /dev/null                          ; or die "libvirt's session daemon doesn't start"

# libvirt sets QEMU's core file size limit to "unlimited", unless its qemu.conf says otherwise (max_core).
# A daemon started from a shell whose hard limit is lower, as under sudo, can't: the VM doesn't start
# ("cannot limit core file size"). The daemon has the limits of the shell it was first started from.
#
set --local libvirt_conf $XDG_CONFIG_HOME
test -n "$libvirt_conf"; or set libvirt_conf $HOME/.config
set libvirt_conf $libvirt_conf/libvirt/qemu.conf

set --local daemon   ( cat $XDG_RUNTIME_DIR/libvirt/virtqemud.pid 2> /dev/null )
set --local core     unlimited
set --local max_core

test -n "$daemon" -a -r /proc/$daemon/limits
and set core ( string match --regex --groups-only '^Max core file size\s+\S+\s+(\S+)' < /proc/$daemon/limits )

test -f $libvirt_conf
and set max_core ( string match --regex '^\s*max_core\s*=.*' < $libvirt_conf )

if test "$core" != unlimited -a -z "$max_core"

	echo "up.fish: libvirt's daemon can't make core files (its hard limit is $core), and then QEMU doesn't start." >&2
	echo "Either tell libvirt to make none, for your user's VMs:" >&2
	echo >&2
	echo "  mkdir -p "( path dirname $libvirt_conf )"; echo 'max_core = 0' >> $libvirt_conf" >&2
	echo >&2
	echo "or run up.fish from a shell without that limit: `ulimit -Hc` says unlimited there. Either way, stop" >&2
	echo "the daemon first, so that it starts again with the change: kill $daemon" >&2
	exit 1
end


# 3. The VM. tofu shows what it will change and asks first (unless -auto-approve).
#
mkdir -p $data/gitofish/vms; or die "mkdir $data/gitofish/vms"

printf '%s\n'                                                   \
	"# Written by up.fish: this machine's paths, for tofu."     \
	"runtime_dir = \"$XDG_RUNTIME_DIR\""                         \
	"data_dir    = \"$data/gitofish/vms\""                       \
	"image       = \"$image\"" > $here/local.auto.tfvars             ; or die "writing local.auto.tfvars"

if not test -d $here/.terraform
	tofu -chdir=$here init                                                   ; or die "tofu init"
end

tofu -chdir=$here apply $argv                                                ; or die "tofu apply"

set --local host      ( tofu -chdir=$here output -raw host     )
set --local port      ( tofu -chdir=$here output -raw ssh_port )
set --local user      ( tofu -chdir=$here output -raw ssh_user )
set --local url       ( tofu -chdir=$here output -raw url      )
set --local provision ( tofu -chdir=$here output -json provision | python3 -I -c 'import json, sys; print( *json.load( sys.stdin ), sep="\n" )' )


# 4. ssh. The VM is on 127.0.0.1, and gets new host keys each time it is made: like Vagrant, its
#    entry doesn't check them.
#
printf '%s\n'                                     \
	"Host $host"                                  \
	"  HostName 127.0.0.1"                        \
	"  Port $port"                                \
	"  User $user"                                \
	"  UserKnownHostsFile /dev/null"              \
	"  StrictHostKeyChecking no"                  \
	"  LogLevel ERROR"                            \
	| fish $example/ssh.fish                                                 ; or exit 1


# The VM answers ssh some seconds after it starts. cloud-init is still installing fish then: wait for it.
#
echo "up.fish: waiting for $host"

for i in ( seq 60 )
	ssh -o ConnectTimeout=2 -o BatchMode=yes $host true 2> /dev/null; and break
	test $i = 60; and die "$host doesn't answer ssh"
	sleep 2
end

ssh $host cloud-init status --wait > /dev/null; or die "cloud-init failed on $host: see `ssh $host sudo cloud-init status --long`"


# 5. Provisioning: the files of etc/, then provision.fish, as root.
#
echo "up.fish: provisioning $host: nginx, PHP-FPM, MariaDB (the packages take a few minutes)"

ssh $host 'rm -rf /tmp/gitofish-example-etc && mkdir /tmp/gitofish-example-etc'  ; or die "uploading etc/"
tar --create --directory=$example/etc . | ssh $host tar --extract --directory=/tmp/gitofish-example-etc
or die "uploading etc/"

ssh $host sudo fish /dev/stdin ( string escape --style=script -- $provision $url ) < $example/provision.fish
or die "provision.fish failed"


# 6. gitofish.
#
echo "up.fish: installing gitofish (building it takes a few minutes the first time)"

fish $example/install.fish; or exit 1

echo
echo "The site: $url"
