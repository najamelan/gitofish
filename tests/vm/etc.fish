#!/usr/bin/fish --no-config
#
# The etc module (spec §7.11 L3) on a fresh `provisioned` VM: the installer adopts /etc, then pushes,
# server changes, validators, apt and isolation, as root for real.
#
#   ci/vm.fish test-etc           (builds the static binary, runs this twice: plain, then etckeeper)
#
#   tests/vm/etc.fish <static gitofish binary> plain|etckeeper
#
# - plain: /etc has no git repo. Adoption starts a new history.
# - etckeeper: etckeeper is installed and has committed /etc first. Without `remove_etckeeper`, the
#   installer must stop before changing anything, and warns about the private keys in the history.
#   With it and `scrub_history`, the history is kept without the keys.
#
# Output: one PASS/FAIL line per check. Exit status: the number of failures.

set --global repo     ( realpath ( status dirname )/../.. )
set --global vagrant  ssh -F $repo/vm/.state/ssh_config default
set --global work     ( mktemp --directory --tmpdir gitofish-etc.XXXXXX )
set --global failures 0
set --global binary   $argv[1]
set --global mode     $argv[2]

test -f "$binary"; and contains -- "$mode" plain etckeeper
or begin; echo "usage: etc.fish <static gitofish binary> plain|etckeeper"; exit 2; end


function root; $vagrant sudo $argv; end

# A shell script (the arguments, one line each) as root on the server. The vagrant user's login shell
# is fish: the script goes to sh on stdin.
#
function root_sh; string join \n -- $argv | $vagrant sudo sh -e; end

function ok  --argument-names what; if $argv[2..]; echo "PASS  $what"; else; echo "FAIL  $what"; set failures (math $failures + 1); end; end
function nok --argument-names what; if not $argv[2..]; echo "PASS  $what"; else; echo "FAIL  $what (succeeded)"; set failures (math $failures + 1); end; end
function eq  --argument-names what actual expected
	if test "$actual" = "$expected"; echo "PASS  $what"; else; echo "FAIL  $what: expected '$expected', got '$actual'"; set failures (math $failures + 1); end
end
function has --argument-names what text pattern
	if string match --quiet -- "*$pattern*" "$text"; echo "PASS  $what"; else; echo "FAIL  $what: no '$pattern' in:"; printf '      %s\n' $text; set failures (math $failures + 1); end
end
function hasnt --argument-names what text pattern
	if not string match --quiet -- "*$pattern*" "$text"; echo "PASS  $what"; else; echo "FAIL  $what: '$pattern' in:"; printf '      %s\n' $text; set failures (math $failures + 1); end
end

# Owner, group and mode of a path on the server: `root:shadow:640`. No spaces: the command goes through
# the remote login shell as words.
#
function stat_of; root stat --format %U:%G:%a $argv[1]; end


# ---- Setup -------------------------------------------------------------------------------------

echo "== setup ($mode)"

# admin: admin of both instances. dev: a content developer only.
#
mkdir -p $work/tpl
ssh-keygen -q -t ed25519 -N "" -C admin@etc-test -f $work/admin
ssh-keygen -q -t ed25519 -N "" -C dev@etc-test   -f $work/dev

set --local host_ip ( string match --regex --groups-only '^\s*HostName\s+(\S+)' < $repo/vm/.state/ssh_config )[1]
set --local port    ( string match --regex --groups-only '^\s*Port\s+(\S+)'     < $repo/vm/.state/ssh_config )[1]

for spec in etc:gitetc:admin dev-etc:gitetc:dev content:gitcontent:admin
	set --local f ( string split : $spec )
	printf '%s\n' "Host $f[1]" "  HostName $host_ip" "  Port $port" "  User $f[2]" "  IdentityFile $work/$f[3]" \
		"  IdentitiesOnly yes" "  BatchMode yes" "  StrictHostKeyChecking no" "  UserKnownHostsFile /dev/null" "  LogLevel ERROR" >> $work/ssh_config
end

function dev
	env GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_TEMPLATE_DIR=$work/tpl \
		GIT_AUTHOR_NAME=admin GIT_AUTHOR_EMAIL=a@x GIT_COMMITTER_NAME=admin GIT_COMMITTER_EMAIL=a@x \
		GIT_SSH_COMMAND="ssh -F $work/ssh_config" git $argv
end

# The installer's configuration. Further arguments: etc.scrub_history.
#
function config --argument-names remove_etckeeper
	set --local scrub
	set --query argv[2]; and set scrub "  scrub_history:" ( printf '    - "%s"\n' $argv[2..] )

	printf '%s\n' \
		"server:" \
		"  host: default" \
		"  ssh_config: $repo/vm/.state/ssh_config" \
		"binary: $binary" \
		"content:" \
		"  admins:" \
		"    - { name: admin, key: $work/admin.pub }" \
		"    - { name: dev,   key: $work/dev.pub   }" \
		"  repos:" \
		"    - { name: website, runtime_group: www-data }" \
		"etc:" \
		"  remove_etckeeper: $remove_etckeeper" \
		$scrub \
		"  admins:" \
		"    - { name: admin, key: $work/admin.pub }" > $work/install.yml
	echo $work/install.yml
end


if test $mode = etckeeper

	root_sh "DEBIAN_FRONTEND=noninteractive apt-get -q -y install etckeeper > /dev/null" \
		"etckeeper commit 'before gitofish' > /dev/null || true"

	ok "etckeeper has committed /etc" root test -d /etc/.git


	echo "== install without remove_etckeeper: refused, nothing changed"

	set --local out ( $repo/installer/gitofish-install.fish ( config false ) 2>&1 )
	has   "the installer stops"           "$out" "To approve, add 'remove_etckeeper: true'"
	has   "it warns about the keys"       "$out" "holds private keys"
	has   "naming them"                   "$out" "ssh/ssh_host_ed25519_key"
	nok   "no user gitetc"                root getent passwd gitetc
	nok   "no user gitcontent"            root getent passwd gitcontent
	nok   "no /etc/gitofish"              root test -e /etc/gitofish
	ok    "etckeeper still installed"     root test -x /usr/bin/etckeeper
end


echo "== install"

if test $mode = etckeeper
	ok "the installer" $repo/installer/gitofish-install.fish ( config true "ssh/ssh_host_*_key" "ssl/private/" )
else
	ok "the installer" $repo/installer/gitofish-install.fish ( config true )
end


# ---- Adoption ----------------------------------------------------------------------------------

echo "== adoption"

eq    "/etc/.git is a gitfile"        ( stat_of /etc/.git )                       "root:root:600"
eq    "the git dir is root's"         ( stat_of /var/lib/gitofish-etc/etc.git )   "root:root:700"
eq    "the state dir is root's"       ( stat_of /var/lib/gitofish-etc )           "root:root:700"
ok    "the apt hooks"                 root test -f /etc/apt/apt.conf.d/05gitofish

set --local log ( root git --git-dir=/var/lib/gitofish-etc/etc.git log --format=%s deploy )
has   "then the installer's record"   "$log[1]" "gitofish installer: "
eq    "the adoption commit"           "$log[2]" "gitofish: adopted the server's files"

if test $mode = etckeeper
	nok   "etckeeper removed"             root test -e /usr/bin/etckeeper
	nok   "its .etckeeper removed"        root test -e /etc/.etckeeper
	ok    "its history kept"              test ( count $log ) -gt 2

	for git_dir in /var/lib/gitofish-etc/etc.git /home/gitetc/repositories/etc.git
		set --local keys ( root git --git-dir=$git_dir log --all --format= --name-only -- "ssh/ssh_host_*_key" "ssl/private/" )
		eq    "without the keys: $git_dir"  "$keys" ""
	end
	nok   "no backup refs left"           root git --git-dir=/var/lib/gitofish-etc/etc.git rev-parse --verify --quiet refs/original/refs/heads/master
	ok    "the keys still ignored"        root grep --quiet --fixed-strings "ssl/private/" /etc/.gitignore
else
	eq    "a new history"                 ( count $log ) 2
end

ok    "Let's Encrypt's keys ignored"  root grep --quiet --line-regexp --fixed-strings "'letsencrypt/archive/*/privkey*.pem'" /etc/.gitignore

ok    "clone etc"                     dev clone --quiet --origin live etc:etc $work/etc

set --local clone $work/etc

ok    "shadow is tracked"             test -f $clone/shadow
nok   "the ssh host keys are not"     test -e $clone/ssh/ssh_host_ed25519_key
ok    "their public halves are"       test -f $clone/ssh/ssh_host_ed25519_key.pub
ok    ".gitofish.yml"                 test -f $clone/.gitofish.yml
has   "with shadow's owner and mode"  ( cat $clone/.gitofish.yml | string collect ) '"shadow": 0640 :shadow'
eq    "hostname as on the server"     ( cat $clone/hostname ) ( root cat /etc/hostname )

# Applying the generated rules changes nothing: the next SYNC finds no difference, and makes no commit.
#
ok    "fetch"                         dev -C $clone fetch --quiet live
eq    "no server commit after it"     ( dev -C $clone rev-parse live/deploy ) ( dev -C $clone rev-parse HEAD )


# ---- Deploying -----------------------------------------------------------------------------------

echo "== deploying owners and modes"

echo "plain = 1"  > $clone/gitofish-a.conf
echo "group = 1"  > $clone/gitofish-b.conf
printf '%s\n' "" "  gitofish-b.conf: 0640 :adm" >> $clone/.gitofish.yml

ok    "push"                          dev -C $clone add --all
ok    "commit"                        dev -C $clone commit --quiet --message "two config files"
ok    "push them"                     dev -C $clone push --quiet live deploy

eq    "a new file without a rule"     ( stat_of /etc/gitofish-a.conf ) "root:root:600"  # no "**" rule after adoption
eq    "with a rule"                   ( stat_of /etc/gitofish-b.conf ) "root:adm:640"


echo "== owners and modes changed on the server"

root_sh "chmod 0644 /etc/shadow" "chgrp www-data /etc/gitofish-b.conf"

ok    "fetch"                         dev -C $clone fetch --quiet live
eq    "a SECURITY commit"             ( dev -C $clone log -1 --format=%s live/deploy ) "SECURITY: New/Modified files appeared on server"

set --local diff ( dev -C $clone diff HEAD live/deploy -- .gitofish.yml | string collect )
has   "shadow's change recorded"      "$diff" '+  "shadow": 0644 :shadow'
has   "the chgrp recorded"            "$diff" '+  "gitofish-b.conf": 0640 :www-data'

# The developer undoes it: merge, take back their own .gitofish.yml (the recorded rule for
# gitofish-b.conf replaced theirs), push. The deploy puts the owners and modes back.
#
ok    "merge"                         dev -C $clone merge --quiet --ff-only live/deploy
ok    "their own rules back"          dev -C $clone checkout HEAD~ -- .gitofish.yml
ok    "commit the revert"             dev -C $clone commit --quiet --all --message "undo the server's changes"
ok    "push the revert"               dev -C $clone push --quiet live deploy

eq    "shadow restored"               ( stat_of /etc/shadow )          "root:shadow:640"
eq    "the group restored"            ( stat_of /etc/gitofish-b.conf ) "root:adm:640"

ok    "fetch"                         dev -C $clone fetch --quiet live
eq    "nothing more to record"        ( dev -C $clone rev-parse live/deploy ) ( dev -C $clone rev-parse HEAD )


# ---- Validators ----------------------------------------------------------------------------------

echo "== validators"

echo "vagrant ALL=(ALL ALL" > $clone/sudoers.d/zz-broken
ok    "commit a broken sudoers"       dev -C $clone add --all
ok    "commit"                        dev -C $clone commit --quiet --message "broken sudoers"
set --local out ( dev -C $clone push live deploy 2>&1 | string collect )
has   "the push is rejected"          "$out" "the sudoers validator rejected"
nok   "the file is not in /etc"       root test -e /etc/sudoers.d/zz-broken
ok    "sudo still works"              root true
ok    "drop the commit"               dev -C $clone reset --quiet --hard HEAD~

echo "Portx 22" >> $clone/ssh/sshd_config
ok    "commit a broken sshd_config"   dev -C $clone commit --quiet --all --message "broken sshd_config"
set out ( dev -C $clone push live deploy 2>&1 | string collect )
has   "the push is rejected"          "$out" "the sshd validator rejected"
ok    "sshd_config restored"          root sshd -t
ok    "drop the commit"               dev -C $clone reset --quiet --hard HEAD~


# ---- apt -----------------------------------------------------------------------------------------

echo "== apt"

root_sh "echo manual > /etc/gitofish-manual.conf"
set out ( root_sh "DEBIAN_FRONTEND=noninteractive apt-get -q -y install screen 2>&1" | string collect )
hasnt "the hooks didn't fail"         "$out" "gitofish: the apt hook failed"

set --local subjects ( root git --git-dir=/var/lib/gitofish-etc/etc.git log -2 --format=%s deploy )
has   "a commit named after it"       "$subjects[1]" "apt: installed screen"
eq    "the change before: its own"    "$subjects[2]" "SECURITY: New/Modified files appeared on server"

ok    "fetch"                         dev -C $clone fetch --quiet live
eq    "pushed"                        ( dev -C $clone log -1 --format=%s live/deploy ) "$subjects[1]"
ok    "screenrc in it"                dev -C $clone cat-file -e live/deploy:screenrc
eq    "the lock is free"              ( root cat /var/lib/gitofish-etc/etc.lock | string collect --allow-empty ) ""


# ---- Checks and actions (spec §8) ---------------------------------------------------------------

echo "== checks and reloads"

root_sh "DEBIAN_FRONTEND=noninteractive apt-get -q -y install nginx curl > /dev/null 2>&1"
ok    "nginx runs"                    root systemctl is-active --quiet nginx
ok    "fetch the apt commit"          dev -C $clone fetch --quiet live
ok    "merge it"                      dev -C $clone merge --quiet --ff-only live/deploy

# A broken configuration: nginx -t refuses it, the running nginx never sees it.
#
echo "garbage;" >> $clone/nginx/nginx.conf
ok    "commit a broken nginx.conf"    dev -C $clone commit --quiet --all --message "broken nginx.conf"
set out ( dev -C $clone push live deploy 2>&1 | string collect )
has   "the push is rejected"          "$out" "the check of on_deploy 'nginx' failed"
ok    "nginx.conf restored"           root nginx -t -q
ok    "nginx still runs"              root systemctl is-active --quiet nginx
ok    "drop the commit"               dev -C $clone reset --quiet --hard HEAD~

# A good one: live after the push, through the reload.
#
mkdir -p $clone/nginx/conf.d
echo 'server { listen 8081; location / { return 200 "reloaded by gitofish"; } }' > $clone/nginx/conf.d/gitofish.conf
ok    "add a server"                  dev -C $clone add --all
ok    "commit it"                     dev -C $clone commit --quiet --message "nginx: a server on 8081"
ok    "push it"                       dev -C $clone push --quiet live deploy
eq    "served after the reload"       ( root curl --silent http://localhost:8081/ ) "reloaded by gitofish"

# Entries of our own: an action's output reaches the developer; a failed one leaves the push in place.
#
printf '%s\n' "" "on_deploy:" \
	"  hello: { when: [ gitofish-hello.conf ], run: [ sh, -c, \"echo hello from the server\" ] }" \
	"  fails: { when: [ gitofish-hello.conf ], run: [ sh, -c, \"echo oops; exit 1\" ] }" >> $clone/.gitofish.yml
echo "hello" > $clone/gitofish-hello.conf
ok    "add our entries"               dev -C $clone add --all
ok    "commit them"                   dev -C $clone commit --quiet --message "our own on_deploy"
set out ( dev -C $clone push live deploy 2>&1 | string collect )
ok    "fetch"                         dev -C $clone fetch --quiet live
eq    "the push succeeded"            ( dev -C $clone rev-parse live/deploy ) ( dev -C $clone rev-parse HEAD )
has   "the action's output is shown"  "$out" "gitofish: hello: hello from the server"
has   "the failed one too"            "$out" "gitofish: fails: oops"
has   "and that the deploy stays"     "$out" "The deploy stays"
ok    "the file is live"              root test -f /etc/gitofish-hello.conf
nok   "no deploy record left"         root test -e /var/lib/gitofish-etc/etc.deploy

# Ctrl-C during the deploy (spec §6.1 E32, E40, §91.4): the push lands, and its actions still run in the
# hook's committed state, though gitolite skips POST_GIT once the developer is gone. The first action's
# output reaches nobody: that doesn't stop the next one (F5).
#
printf '%s\n' \
	"  slow  : { when: [ gitofish-slow.conf ], check: [ sleep, \"4\" ] }" \
	"  talk  : { when: [ gitofish-slow.conf ], run: [ sh, -c, \"echo one; echo two\" ] }" \
	"  marker: { when: [ gitofish-slow.conf ], run: [ touch, /run/gitofish-ctrl-c ] }" >> $clone/.gitofish.yml
echo "slow" > $clone/gitofish-slow.conf
ok    "add a slow check"              dev -C $clone add --all
ok    "commit it"                     dev -C $clone commit --quiet --message "a slow check"
set --local new ( dev -C $clone rev-parse HEAD )
setsid -f env GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_SSH_COMMAND="ssh -F $work/ssh_config" \
	git -C $clone push live deploy > $work/ctrl-c.out 2>&1
sleep 2
set --local pusher ( pgrep -n -f "git -C $clone push live deploy" )
ok    "Ctrl-C during the deploy"      kill -INT -- -( ps -o pgid= -p $pusher | string trim )
sleep 8
eq    "the push landed"               ( dev -C $clone ls-remote live refs/heads/deploy | string split \t )[1] $new
ok    "its actions ran"               root test -e /run/gitofish-ctrl-c
nok   "no deploy record left"         root test -e /var/lib/gitofish-etc/etc.deploy
eq    "the file is live"              ( root cat /etc/gitofish-slow.conf ) slow
root rm -f /run/gitofish-ctrl-c
ok    "fetch"                         dev -C $clone fetch --quiet live

# A deploy killed during its slow check, after the checkout, before git moves the branch (spec §6.3, V3):
# the push fails, and the next operation's RECOVER puts the previous version back.
#
echo "killed" > $clone/gitofish-slow.conf
ok    "commit a change"               dev -C $clone commit --quiet --all --message "killed during its check"
setsid -f env GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_SSH_COMMAND="ssh -F $work/ssh_config" \
	git -C $clone push live deploy > $work/kill.out 2>&1
sleep 2
eq    "the deploy is half way"        ( root cat /var/lib/gitofish-etc/etc.deploy | string split ' ' )[3] deploying
ok    "kill -9 the deploy"            root pkill -9 -f "'^/usr/local/lib/gitofish/gitofish --config .* deploy'"
sleep 3
eq    "the push didn't land"          ( dev -C $clone ls-remote live refs/heads/deploy | string split \t )[1] $new
nok   "no deploy record left"         root test -e /var/lib/gitofish-etc/etc.deploy
eq    "the previous version is back"  ( root cat /etc/gitofish-slow.conf ) slow
ok    "drop the commit"               dev -C $clone reset --quiet --hard live/deploy

# The same, with its gitolite-shell killed too, so that no POST_GIT recovers it: a crash. An admin at the
# console runs `gitofish recover` (spec §6.7 E50, V6).
#
echo "console" > $clone/gitofish-slow.conf
ok    "commit a change"               dev -C $clone commit --quiet --all --message "a crash during its check"
setsid -f env GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_SSH_COMMAND="ssh -F $work/ssh_config" \
	git -C $clone push live deploy > $work/crash.out 2>&1
sleep 2
eq    "the deploy is half way"        ( root cat /var/lib/gitofish-etc/etc.deploy | string split ' ' )[3] deploying
ok    "kill -9 its gitolite-shell"    root pkill -9 -u gitetc -f gitolite-shell
ok    "kill -9 the deploy"            root pkill -9 -f "'^/usr/local/lib/gitofish/gitofish --config .* deploy'"
sleep 3
eq    "the record stays"              ( root cat /var/lib/gitofish-etc/etc.deploy | string split ' ' )[3] deploying
eq    "the new version is live"       ( root cat /etc/gitofish-slow.conf ) console
set --local out ( root /usr/local/lib/gitofish/gitofish --config /etc/gitofish/etc.yml recover \
	--repo etc --tree /etc --git-dir /var/lib/gitofish-etc/etc.git --branch deploy 2>&1 )
has   "gitofish recover says so"      "$out" "is finished or undone"
nok   "no deploy record left"         root test -e /var/lib/gitofish-etc/etc.deploy
eq    "the previous version is back"  ( root cat /etc/gitofish-slow.conf ) slow
eq    "the lock is free"              ( root cat /var/lib/gitofish-etc/etc.lock | string collect --allow-empty ) ""
set out ( root /usr/local/lib/gitofish/gitofish --config /etc/gitofish/etc.yml recover \
	--repo etc --tree /etc --git-dir /var/lib/gitofish-etc/etc.git --branch deploy 2>&1 )
has   "run again, nothing to do"      "$out" "has no deploy that didn't end"
ok    "drop the commit"               dev -C $clone reset --quiet --hard live/deploy

# Every restore so far (validators, checks, kills) left the empty directories of /etc alone: git can't
# track them, and a checkout that removes untracked files removed them all (spec §6.7 E58).
#
ok    "empty directories survive"     root test -d /etc/apt/preferences.d

# A changed unit file is picked up: the built-in daemon-reload.
#
mkdir -p $clone/systemd/system
printf '%s\n' "[Service]" "Type=oneshot" "ExecStart=/bin/true # v1" > $clone/systemd/system/gitofish-test.service
ok    "add a unit"                    dev -C $clone add --all
ok    "commit it"                     dev -C $clone commit --quiet --message "a unit"
ok    "push it"                       dev -C $clone push --quiet live deploy
eq    "systemd knows it"              ( root systemctl show --property=LoadState gitofish-test ) "LoadState=loaded"

string replace v1 v2 < $clone/systemd/system/gitofish-test.service > $work/unit; and cp $work/unit $clone/systemd/system/gitofish-test.service
ok    "commit a change to it"         dev -C $clone commit --quiet --all --message "the unit, v2"
ok    "push it"                       dev -C $clone push --quiet live deploy
eq    "no daemon-reload needed"       ( root systemctl show --property=NeedDaemonReload gitofish-test ) "NeedDaemonReload=no"
eq    "the lock is free"              ( root cat /var/lib/gitofish-etc/etc.lock | string collect --allow-empty ) ""


# ---- Isolation -----------------------------------------------------------------------------------

echo "== access rules (§3.4)"

function gitolite_etc; root -u gitetc --set-home /usr/local/lib/gitolite/src/gitolite $argv; end

ok    "admin may push the deploy branch"        gitolite_etc access -q etc admin W refs/heads/deploy
nok   "admin may not rewind it (P4)"            gitolite_etc access -q etc admin + refs/heads/deploy
nok   "admin may not delete it"                 gitolite_etc access -q etc admin D refs/heads/deploy
ok    "admin may rewind other branches"         gitolite_etc access -q etc admin + refs/heads/feature
ok    "root may rewind the deploy branch (P3)"  gitolite_etc access -q etc root  + refs/heads/deploy
nok   "root may not push other branches"        gitolite_etc access -q etc root  W refs/heads/feature


echo "== isolation"

nok   "a content developer can't reach the etc instance"  ssh -F $work/ssh_config -o BatchMode=yes dev-etc info
nok   "the content file owner can't read the etc state"   root -u content ls /var/lib/gitofish-etc
nok   "nor the content hosting user"                      root -u gitcontent ls /var/lib/gitofish-etc
nok   "gitetc can't read the git dir"                     root -u gitetc ls /var/lib/gitofish-etc


rm -rf $work

echo
echo "$failures failure(s)"
exit $failures
