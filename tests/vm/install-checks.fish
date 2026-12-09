#!/usr/bin/fish
#
# Checks that the installer did its job, on the test VM in the `installed` state.
#
#   ci/vm.fish test-install     (restores or builds the `installed` snapshot, then runs this)
#   ci/vm.fish test-e2e         (a fresh installation with the real binary: runs this with --binary)
#
# --binary: the installation has the real gitofish binary instead of the placeholder. The checks that
# expect the placeholder to refuse then expect gitofish to work.
#
# Two parts:
#
# 1. tests/vm/install-checks-server.fish, run as root in the VM: files, modes, users, sudoers, gitolite.
# 2. Checks from the host, as the developer would see the server: over real SSH, with the admin key
#    that ci/vm.fish generated for this installation.
#
# Exit status: 0 when every check passes.

set --local repo  ( realpath ( status dirname )/../.. )
set --local state $repo/vm/.state
set --local ssh   ssh -F $state/ssh_config

set --global failures 0
set --global binary   false
contains -- --binary $argv; and set binary true


# 1. On the server.
#
$ssh default 'cat > /tmp/install-checks-server.fish' < $repo/tests/vm/install-checks-server.fish
or begin; echo "can't upload the server checks"; exit 1; end

$ssh default sudo fish /tmp/install-checks-server.fish ( test $binary = true; and echo --binary )
set failures $status


# 2. From the host, as the developer `admin`.
#
echo "== From the host, as the developer (over ssh)"

function check --argument-names description
	set --local out ( $argv[2..] 2>&1 )
	if test $status -eq 0
		echo "PASS  $description"
	else
		echo "FAIL  $description"; printf '      | %s\n' $out
		set failures ( math $failures + 1 )
	end
end

function refuse --argument-names description
	set --local out ( $argv[2..] 2>&1 )
	if test $status -ne 0
		echo "PASS  $description"
		printf '      | %s\n' ( string match --regex 'gitofish.*|FATAL.*|DENIED.*' -- $out )[1]
	else
		echo "FAIL  $description (it succeeded)"; printf '      | %s\n' $out
		set failures ( math $failures + 1 )
	end
end

# Git on the host as a developer, without the host user's own git configuration and hooks.
#
set --local work ( mktemp --directory )

function dev --inherit-variable work --inherit-variable ssh
	env GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_TEMPLATE_DIR=$work/no-template \
		GIT_AUTHOR_NAME=admin GIT_AUTHOR_EMAIL=admin@example.org GIT_COMMITTER_NAME=admin GIT_COMMITTER_EMAIL=admin@example.org \
		GIT_SSH_COMMAND="$ssh" git $argv
end

mkdir $work/no-template

check "admin can clone gitolite-admin" dev clone --quiet git:gitolite-admin $work/gitolite-admin

check "gitolite-admin holds the installer's gitolite.conf" \
	grep --quiet --extended-regexp '^repo website$' $work/gitolite-admin/conf/gitolite.conf

check "gitolite-admin holds the admin's key" test -f $work/gitolite-admin/keydir/admin.pub


# A managed repo: every git operation goes through the PRE_GIT trigger to the gitofish binary.
# Until the binary exists the placeholder refuses, so these must fail, with its message: this
# checks the wiring gitolite → trigger → sudo → binary, and that it fails closed (P6).
#
if test $binary = true

	# The real binary: a fetch before any push syncs nothing and works (H8). Pushes are the push flow
	# test's job (tests/vm/push-flow.fish), which needs the repo untouched.
	#
	check "a fetch of website reaches gitofish, which lets it through (H8)" dev ls-remote git:website

else

	refuse "a fetch of website reaches gitofish (placeholder refuses)" dev ls-remote git:website

	mkdir $work/website
	dev -C $work/website init --quiet --initial-branch=deploy
	echo hello > $work/website/index.html
	dev -C $work/website add index.html
	dev -C $work/website commit --quiet -m first

	refuse "a push to website reaches gitofish (placeholder refuses)" dev -C $work/website push git:website deploy

end

# css has no tree: gitofish leaves it alone (P1).
#
check "css is not managed: ls-remote works" dev ls-remote git:css

refuse "the admin key can't open a shell" $ssh -o RequestTTY=no git true

rm -rf $work


echo
if test $failures -eq 0
	set_color --bold green; echo "All install checks passed."; set_color normal
else
	set_color --bold red; echo "$failures install check(s) failed."; set_color normal
end

exit $failures
