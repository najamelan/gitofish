#!/usr/bin/fish
#
# gitofish installer, phase 1 (spec §3): run on the dev machine.
#
#   installer/gitofish-install.fish [--dry-run] <config.yml>
#
# On a server with gitofish already, the same command upgrades it and adds modules (spec §3.6): it
# compares the configuration with the server's install record and prints the plan first. With
# --dry-run, it stops after the plan and the checks, and changes nothing.
#
# Does as much as possible from here, over SSH, to prepare for the interactive installer of phase 2
# (spec §3.1, Q48):
#
# 1. validate the configuration and the admins' keys locally, before touching the server;
# 2. make sure the server has fish, which the server side of the installer is written in;
# 3. upload a stage directory: the configuration as fish variables, the keys, the files to install;
# 4. run installer/server/install.fish there as root, through sudo;
# 5. remove the stage directory from the server again.
#
# Requirements:
#
# - here:   fish, python3 with PyYAML (to read the YAML configuration), ssh, ssh-keygen, tar;
# - server: SSH access as a user that may run `sudo` without a password (`sudo -n`). Phase 1 can't
#           ask for a password: sudo runs without a terminal.
#
# See installer/example.yml for the configuration.

set --local installer ( realpath ( status dirname ) )


function die
	set_color --bold red
	echo " ◉ gitofish-install: $argv" >&2
	set_color normal
	exit 1
end


set --local dry_run false

if test "$argv[1]" = --dry-run
	set dry_run true
	set --erase argv[1]
end

if test ( count $argv ) -ne 1; or contains -- $argv[1] -h --help

	sed --quiet '3,27p' ( status filename ) | string replace --regex '^# ?' ''
	exit 2

end

set --local config_file $argv[1]

for cmd in python3 ssh ssh-keygen tar
	command --query $cmd; or die "$cmd is required on this machine"
end

python3 -I -c 'import yaml' 2>/dev/null; or die "python3 needs PyYAML to read the configuration (e.g. package python-yaml)"


# 1. Validate. The stage directory is private: it holds the configuration and keys.
#
set --local stage ( mktemp --directory --tmpdir gitofish-install.XXXXXX ); or die "mktemp"

function cleanup --on-event fish_exit --inherit-variable stage
	rm -rf $stage
end

python3 -I $installer/lib/config.py $config_file > $stage/config.fish; or exit 1

source $stage/config.fish

# The admins' keys, one keydir per instance: keydir/ (content), keydir-etc/ (etc).
#
# usage: stage_keys <keydir> <names…> -- <key files…>
#
function stage_keys --inherit-variable stage --argument-names keydir

	# Ranges must not run backwards: fish would read $argv[2..1] as two elements, reversed.
	#
	set --local sep ( contains --index -- -- $argv )
	set --local names
	set --local keys

	test $sep -gt 2              ; and set names $argv[2..( math $sep - 1 )]
	test $sep -lt ( count $argv ); and set keys  $argv[( math $sep + 1 )..]

	mkdir $stage/$keydir

	for i in ( seq ( count $names ) )

		# One line, a valid public key: gitolite would refuse it later, on the server, with less context.
		#
		test ( count ( string match --invert '' < $keys[$i] ) ) -eq 1         ; or die "$keys[$i]: a public key file has exactly one line"
		ssh-keygen -l -f $keys[$i] > /dev/null 2>&1                           ; or die "$keys[$i]: not a valid ssh public key"
		string match --quiet --regex 'PRIVATE KEY' < $keys[$i]               ; and die "$keys[$i]: this is a private key"

		cp $keys[$i] $stage/$keydir/$names[$i].pub

	end

end

stage_keys keydir     $gtf_admin_name     -- $gtf_admin_key
stage_keys keydir-etc $gtf_etc_admin_name -- $gtf_etc_admin_key

cp -r $installer/server $installer/files $stage/

if test -n "$gtf_binary"
	cp $gtf_binary $stage/binary
end


# The ssh command for every step. BatchMode: never hang on a password prompt.
#
set --local ssh ssh -o BatchMode=yes

test -n "$gtf_ssh_config"; and set ssh $ssh -F $gtf_ssh_config

set ssh $ssh $gtf_ssh_host

$ssh true; or die "can't reach the server with: $ssh"

$ssh sudo --non-interactive true; or die "the ssh user can't run sudo without a password on the server"


# The install record (spec §3.6): a first install, or what is installed. `test` and `cat` work the same
# in any login shell.
#
set --local record /etc/gitofish/installed.yml

if $ssh sudo --non-interactive test -f $record

	$ssh sudo --non-interactive cat $record > $stage/installed.yml; or die "reading $record on the server"

	python3 -I $installer/lib/config.py $config_file $stage/installed.yml > $stage/config.fish; or exit 1
	source $stage/config.fish

	if test $gtf_resume = true
		echo "A run of the installer stopped on this server: this one finishes it (spec §6.9)."
	end

	test $gtf_installed = true
	and echo "gitofish is installed on this server: installer $gtf_record_installer, binary $gtf_record_binary."

	echo "This run will:"
	printf '  - %s\n' $gtf_plan

	test $gtf_installed = true
	and echo "  - install again the binary, the triggers and hooks, the sudoers files, the server configurations, gitolite's rc and the pinned gitolite"

else if $ssh sudo --non-interactive test -e /etc/gitofish -o -e $gtf_path_gitofish

	die "the server has gitofish (/etc/gitofish or $gtf_path_gitofish), but no install record ($record):" \
		"it was installed before the installer kept one. Running the installer again needs the record."

else

	echo "No gitofish on this server: a first install."

	if test $dry_run = true
		echo "Dry run: nothing changed."
		exit 0
	end

end


# What the record says installed this. Not a release version: the installer's commit.
#
set --local installer_version ( git -C $installer describe --always --tags --dirty 2>/dev/null ); or set installer_version unknown

printf 'set --global %s %s\n' gtf_installer_version ( string escape -- $installer_version ) gtf_dry_run $dry_run >> $stage/config.fish


# 2. fish on the server. This is the one command that isn't fish: there is no fish yet. The
#    package manager is detected, like in install.fish.
#
# ssh hands the command to the login shell of the ssh user, which may be anything (fish on the test VM),
# so run sh explicitly. The script has no single quotes: those mean the same in sh and fish.
#
set --local bootstrap \
	"command -v fish >/dev/null && exit 0" \
	"if command -v apt-get >/dev/null; then" \
	"  sudo -n env DEBIAN_FRONTEND=noninteractive apt-get -q update >/dev/null &&" \
	"  sudo -n env DEBIAN_FRONTEND=noninteractive apt-get -q -y install fish >/dev/null" \
	"elif command -v dnf >/dev/null; then" \
	"  sudo -n dnf -q -y install fish" \
	"else" \
	"  echo no supported package manager found >&2; exit 1" \
	"fi"

# `string collect`: a command substitution is split at newlines, which would make one `sh -c` per line.
#
$ssh "sh -c '"( string join \n $bootstrap | string collect )"'"
or die "installing fish on the server failed"


# 3. Upload. mktemp on the server gives a directory only the ssh user can read; root reads it
#    through sudo.
#
set --local remote_stage ( $ssh mktemp --directory --tmpdir gitofish-install.XXXXXX ); or die "mktemp on the server"

tar --create --directory=$stage . | $ssh tar --extract --directory=$remote_stage
or die "uploading to $remote_stage"


# 4. Install.
#
$ssh sudo --non-interactive fish $remote_stage/server/install.fish $remote_stage
set --local result $status


# 5. The stage holds the configuration: don't leave it behind, also not on failure.
#
$ssh rm -rf $remote_stage

exit $result
