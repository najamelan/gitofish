#!/usr/bin/fish
#
# Manage the test VM and its snapshots. See spec/04-test-environment.md §4.3.
#
# Usage: ci/vm.fish provisioned    # make sure the VM runs in the `provisioned` state (fresh server)
#        ci/vm.fish installed      # make sure the VM runs in the `installed` state (gitofish installed)
#        ci/vm.fish test-install   # `installed`, then run the install checks (tests/vm/install-checks.fish)
#        ci/vm.fish test-push      # build the static binary, `installed`, then run tests/vm/push-flow.fish
#        ci/vm.fish test-e2e       # build the static binary, install it on a fresh VM, run all VM tests,
#                                  # then the etc module's (test-etc) and test-reinstall
#        ci/vm.fish test-tutorial  # build the static binary, `provisioned`, run the book's tutorial
#        ci/vm.fish test-etc       # build the static binary, the etc module from `provisioned`, twice
#        ci/vm.fish test-reinstall # build the static binary, run the installer again and again (§3.6)
#        ci/vm.fish ssh-config     # (re)write vm/.state/ssh_config
#        ci/vm.fish status         # show the VM and its snapshots
#        ci/vm.fish destroy        # remove the VM entirely (from scratch next time)
#
# Snapshots are named after a hash of their inputs, e.g. `provisioned-1a2b3c4d`. When an input changes,
# the stage is rebuilt and a new snapshot is saved:
#
# - provisioned: every file in vm/. Rebuilding it destroys the VM, so all snapshots go with it.
# - installed:   the provisioned snapshot it starts from, installer/, tests/vm/install.yml.
#
# vm/.state/ (not in git) holds what the host needs to talk to the VM: the ssh config, and the admin key
# of the current `installed` snapshot. The key is generated when that snapshot is built, so it never
# leaves this machine and every installation gets its own.

set --local repo ( realpath ( status dirname )/.. )

set --export VAGRANT_CWD $repo/vm

# The tests run ssh without a terminal: when a key is refused (some checks expect that), ssh would ask
# for a password through a graphical askpass on the host, which takes the keyboard. Fail instead.
#
set --export SSH_ASKPASS_REQUIRE never
set --erase  SSH_ASKPASS

set --global state $repo/vm/.state


# Hash of the files a stage depends on, plus any extra strings (e.g. the name of the snapshot it
# starts from).
#
function inputs_hash --argument-names repo

	pushd $repo
		begin
			sha256sum $argv[2..]
		end | sha256sum | string sub --length 8
	popd

end


function files_under --argument-names repo dir

	pushd $repo
		find $dir -type f -not -path 'vm/.vagrant/*' -not -path 'vm/.state/*' | sort
	popd

end


function snapshots

	vagrant snapshot list --machine-readable 2>/dev/null \
		| string match --regex --groups-only '^[^,]*,[^,]*,ui,detail,(?!==>)(.+)$'

end


function vm_exists

	vagrant status --machine-readable \
		| string match --quiet --regex ',state,(running|poweroff|saved|aborted)$'

end


# The ssh config for the host: `default` is the vagrant user (sudo), `git` is the admin developer,
# talking to gitolite on the same forwarded port.
#
function ssh_config

	mkdir -p $state; chmod 0700 $state

	set --local config ( vagrant ssh-config ); or return 1

	set --local host_ip  ( string match --regex --groups-only '^\s*HostName\s+(\S+)' -- $config )
	set --local port     ( string match --regex --groups-only '^\s*Port\s+(\S+)'     -- $config )

	printf '%s\n' $config \
		"" \
		"Host git" \
		"  HostName $host_ip" \
		"  Port $port" \
		"  User gitcontent" \
		"  IdentityFile $state/admin" \
		"  IdentitiesOnly yes" \
		"  StrictHostKeyChecking no" \
		"  UserKnownHostsFile /dev/null" \
		"  LogLevel ERROR" \
		"" \
		"# Never ask for a password or a passphrase: the tests run without a terminal." \
		"#" \
		"Host *" \
		"  BatchMode yes" > $state/ssh_config

end


function provisioned --argument-names repo

	set --global provisioned_name provisioned-( inputs_hash $repo ( files_under $repo vm ) )

	if vm_exists; and contains -- $provisioned_name ( snapshots )

		echo "Restoring snapshot $provisioned_name"
		vagrant snapshot restore --no-provision $provisioned_name; or return 1
		ssh_config
		return

	end

	echo "No snapshot $provisioned_name, building it from scratch."

	vagrant destroy --force   ; or return 1
	vagrant up --provision    ; or return 1

	# An upgrade may have installed a new kernel. Boot into it before taking the snapshot.
	#
	vagrant reload            ; or return 1

	vagrant snapshot save $provisioned_name; or return 1

	ssh_config

end


function installed --argument-names repo

	# Make sure the provisioned snapshot is current first: installed depends on it.
	#
	set --global provisioned_name provisioned-( inputs_hash $repo ( files_under $repo vm ) )

	set --local inputs ( files_under $repo installer ) tests/vm/install.yml
	set --local name   installed-( begin; echo $provisioned_name; inputs_hash $repo $inputs; end | string join - | sha256sum | string sub --length 8 )

	if test -f $state/admin.snapshot; and test ( cat $state/admin.snapshot ) = $name; and vm_exists; and contains -- $name ( snapshots )

		echo "Restoring snapshot $name"
		vagrant snapshot restore --no-provision $name; or return 1
		ssh_config
		return

	end

	echo "No snapshot $name (or no admin key for it), building it."

	provisioned $repo; or return 1
	install_with $repo $repo/tests/vm/install.yml; or return 1

	# Remove older installed snapshots: they belong to keys we no longer have.
	#
	for old in ( snapshots | string match 'installed-*' )
		vagrant snapshot delete $old
	end

	vagrant snapshot save $name; or return 1
	echo $name > $state/admin.snapshot

end


# Install gitofish on the VM as it is now, with a fresh admin key for this installation.
#
function install_with --argument-names repo config

	rm -f $state/admin $state/admin.pub $state/admin.snapshot
	ssh-keygen -q -t ed25519 -N "" -C "admin@gitofish-test" -f $state/admin; or return 1

	$repo/installer/gitofish-install.fish $config

end


# The release check: the static binary, installed by the installer on a fresh `provisioned` VM, then
# every VM test. No snapshot is taken: the next `installed` restores its own.
#
# The configuration is tests/vm/install.yml with `binary:` added. It is written to vm/.state, so its
# relative paths are rewritten for that directory.
#
function e2e --argument-names repo

	static_binary $repo; or return 1
	provisioned   $repo; or return 1

	set --local config $state/install-e2e.yml

	string replace --all '../../vm/.state/' '' < $repo/tests/vm/install.yml > $config
	echo "binary: $static_binary" >> $config

	install_with $repo $config                         ; or return 1
	$repo/tests/vm/install-checks.fish --binary        ; or return 1
	$repo/tests/vm/push-flow.fish
	set --local failures $status

	# Each from `provisioned` again: the content tests above leave their installation behind.
	#
	etc_tests $repo
	set failures ( math $failures + $status )

	provisioned $repo; or return 1
	$repo/tests/vm/reinstall.fish $static_binary
	set failures ( math $failures + $status )

	return $failures

end


# The etc module, from `provisioned`: once on a plain /etc, once on one that etckeeper manages.
#
function etc_tests --argument-names repo

	static_binary $repo; or return 1

	set --local failures 0

	for mode in plain etckeeper
		provisioned $repo; or return 1
		$repo/tests/vm/etc.fish $static_binary $mode
		set failures ( math $failures + $status )
	end

	return $failures

end


# The server binary, built static for musl (spec §3.5). Needs musl-gcc on the host (§91 X-17).
#
function static_binary --argument-names repo

	set --local target x86_64-unknown-linux-musl

	cargo build --quiet --release --target $target --manifest-path $repo/Cargo.toml; or return 1

	set --local dir ( cargo metadata --format-version 1 --no-deps --manifest-path $repo/Cargo.toml \
		| string match --regex --groups-only '"target_directory":"([^"]+)"' )

	set --global static_binary $dir/$target/release/gitofish

end


switch "$argv[1]"

	case provisioned ; provisioned $repo
	case installed   ; installed   $repo
	case test-install; installed   $repo; and $repo/tests/vm/install-checks.fish
	case test-push   ; static_binary $repo; and installed $repo; and $repo/tests/vm/push-flow.fish $static_binary
	case test-e2e    ; e2e $repo
	case test-tutorial; static_binary $repo; and provisioned $repo; and $repo/tests/vm/tutorial.fish $static_binary
	case test-etc    ; etc_tests $repo
	case test-reinstall; static_binary $repo; and provisioned $repo; and $repo/tests/vm/reinstall.fish $static_binary
	case ssh-config  ; ssh_config
	case status      ; vagrant status; snapshots
	case destroy     ; vagrant destroy --force

	case '*'

		sed -n '5,15p' ( status filename )
		exit 1

end
