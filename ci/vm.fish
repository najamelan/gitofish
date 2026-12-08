#!/usr/bin/fish
#
# Manage the test VM and its snapshots. See spec/04-test-environment.md §4.3.
#
# Usage: ci/vm.fish provisioned   # make sure the VM runs in the `provisioned` state
#        ci/vm.fish status        # show the VM and its snapshots
#        ci/vm.fish destroy       # remove the VM entirely (from scratch next time)
#
# Snapshots are named after the hash of their inputs, e.g. `provisioned-1a2b3c4d`.
# When the inputs change, the VM is rebuilt from scratch and a new snapshot is saved.
#
set --local repo ( realpath ( status dirname )/.. )

set --export VAGRANT_CWD $repo/vm


# Hash of the files a stage depends on.
#
function inputs_hash --argument-names repo

	pushd $repo
		sha256sum $argv[2..] | sha256sum | string sub --length 8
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


function provisioned --argument-names repo

	# Every file in vm/ is an input, except vagrant's own state.
	#
	set --local inputs ( pushd $repo; find vm -type f -not -path 'vm/.vagrant/*' | sort; popd )
	set --local name   provisioned-( inputs_hash $repo $inputs )

	if vm_exists; and contains -- $name ( snapshots )

		echo "Restoring snapshot $name"
		vagrant snapshot restore --no-provision $name
		return

	end

	echo "No snapshot $name, building it from scratch."

	vagrant destroy --force   ; or return 1
	vagrant up --provision    ; or return 1

	# An upgrade may have installed a new kernel. Boot into it before taking the snapshot.
	#
	vagrant reload            ; or return 1

	vagrant snapshot save $name

end


switch "$argv[1]"

	case provisioned; provisioned $repo
	case status     ; vagrant status; snapshots
	case destroy    ; vagrant destroy --force

	case '*'

		sed -n '3,7p' ( status filename )
		exit 1

end
