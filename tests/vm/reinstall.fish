#!/usr/bin/fish --no-config
#
# Running the installer again (spec §3.6 Tests), on a fresh `provisioned` VM: install the content
# module, then run again, add the etc module, try changes that can't be made, upgrade while an operation
# holds a lock, upgrade the binary.
#
#   ci/vm.fish test-reinstall       (builds the static binary, restores `provisioned`, runs this)
#
#   tests/vm/reinstall.fish <static gitofish binary>
#
# Output: one PASS/FAIL line per check. Exit status: the number of failures.

set --global repo     ( realpath ( status dirname )/../.. )
set --global vagrant  ssh -F $repo/vm/.state/ssh_config default
set --global work     ( mktemp --directory --tmpdir gitofish-reinstall.XXXXXX )
set --global failures 0
set --global binary   $argv[1]
set --global install  $repo/installer/gitofish-install.fish

test -f "$binary"; or begin; echo "usage: reinstall.fish <static gitofish binary>"; exit 2; end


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

function stat_of; root stat --format %U:%G:%a $argv[1]; end
function sum_of ; root sha256sum $argv[1] | string split --fields 1 ' '; end


# ---- Setup -------------------------------------------------------------------------------------

echo "== setup"

mkdir -p $work/tpl
ssh-keygen -q -t ed25519 -N "" -C admin@reinstall-test -f $work/admin

set --local host_ip ( string match --regex --groups-only '^\s*HostName\s+(\S+)' < $repo/vm/.state/ssh_config )[1]
set --local port    ( string match --regex --groups-only '^\s*Port\s+(\S+)'     < $repo/vm/.state/ssh_config )[1]

for spec in content:gitcontent etc:gitetc
	set --local f ( string split : $spec )
	printf '%s\n' "Host $f[1]" "  HostName $host_ip" "  Port $port" "  User $f[2]" "  IdentityFile $work/admin" \
		"  IdentitiesOnly yes" "  BatchMode yes" "  StrictHostKeyChecking no" "  UserKnownHostsFile /dev/null" "  LogLevel ERROR" >> $work/ssh_config
end

function dev
	env GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_TEMPLATE_DIR=$work/tpl \
		GIT_AUTHOR_NAME=admin GIT_AUTHOR_EMAIL=a@x GIT_COMMITTER_NAME=admin GIT_COMMITTER_EMAIL=a@x \
		GIT_SSH_COMMAND="ssh -F $work/ssh_config" git $argv
end

# The installer's configuration.
#
#   config [--etc] [--watch] [--file-owner <name>] [--binary <file>] [--repo <name>]
#
function config

	argparse etc watch file-owner= binary= repo= -- $argv; or return 1

	set --local owner  content
	set --local bin    $binary
	set --local extra  ""
	set --local etc
	set --local watch

	set --query _flag_file_owner; and set owner $_flag_file_owner
	set --query _flag_binary    ; and set bin   $_flag_binary
	set --query _flag_repo      ; and set extra "    - { name: $_flag_repo, runtime_group: www-data }"
	set --query _flag_etc       ; and set etc "etc:" "  admins:" "    - { name: admin, key: $work/admin.pub }"
	set --query _flag_watch     ; and set watch "watch:" "  notify:" "    run: [ /usr/local/bin/notify-test, \"{subject}\" ]"

	printf '%s\n' \
		"server:" \
		"  host: default" \
		"  ssh_config: $repo/vm/.state/ssh_config" \
		"binary: $bin" \
		$watch \
		"content:" \
		"  file_owner: $owner" \
		"  admins:" \
		"    - { name: admin, key: $work/admin.pub }" \
		"  repos:" \
		"    - { name: website, runtime_group: www-data }" \
		$extra \
		$etc > $work/install.yml

	echo $work/install.yml
end

# Push a new index.html to website's deploy branch.
#
function push_website --argument-names text
	echo $text > $work/website/index.html
	dev -C $work/website add index.html
	and dev -C $work/website commit --quiet --message "$text"
	and dev -C $work/website push --quiet origin deploy 2>&1
end


# ---- A first install ---------------------------------------------------------------------------

echo "== a first install that stops halfway"

# A sudoers file that isn't gitofish's: the install stops at it, after the groups, gitolite, the
# gitofish dir and the users (spec §6.9 I1).
#
root_sh "echo '# not gitofish' > /etc/sudoers.d/gitofish" "chmod 0440 /etc/sudoers.d/gitofish"

set --local out ( $install ( config ) 2>&1 )
nok   "the installer stops"                 test $status -eq 0
has   "it says it is a first install"       "$out" "a first install"
has   "at the sudoers file"                 "$out" "/etc/sudoers.d/gitofish exists already"

set --local record ( root cat /etc/gitofish/installed.yml | string collect )

has   "the record says it runs"             "$record" "state: installing"
has   "and what it created"                 "$record" "- \"user gitcontent\""

set out ( $install ( config ) 2>&1 )
nok   "again, it stops at the same file"    test $status -eq 0
has   "not at what it created"              "$out" "/etc/sudoers.d/gitofish exists already"

root rm /etc/sudoers.d/gitofish


echo "== first install, finished"

set out ( $install ( config ) 2>&1 )
ok    "the installer"                       test $status -eq 0
has   "it finishes the run that stopped"    "$out" "this one finishes it"
eq    "the install record is root's"        ( stat_of /etc/gitofish/installed.yml ) "root:root:600"

set record ( root cat /etc/gitofish/installed.yml | string collect )

has   "the record says it is installed"     "$record" "state: installed"
hasnt "and no longer what it created"       "$record" "created:"

has   "it records the installer's commit"   "$record" "installer: \""( git -C $repo describe --always --tags --dirty )"\""
has   "it records the binary"               "$record" "binary: \"gitofish "
has   "the configuration"                   "$record" "\"file_owner\": \"content\""
has   "the sudoers file's hash"             "$record" "\"/etc/sudoers.d/gitofish\": \""
has   "the binary's hash"                   "$record" "\"/usr/local/lib/gitofish/gitofish\": \""
has   "gitolite's rc"                       "$record" "\"/home/gitcontent/.gitolite.rc\": \""
hasnt "no key"                              "$record" "ssh-ed25519"
nok   "no timer without watch: (opt in)"    root test -e /etc/systemd/system/gitofish-watch-content.timer

dev clone --quiet content:website $work/website 2>/dev/null
dev -C $work/website checkout --quiet -b deploy
ok    "a push"                              push_website v1
eq    "deployed"                            ( root cat /srv/gitofish/website/index.html ) v1


# ---- Again, nothing changed --------------------------------------------------------------------

echo "== again, the same configuration"

set --local before ( sum_of /etc/gitofish/installed.yml )
set out ( $install ( config ) 2>&1 )
ok    "the installer"                       test $status -eq 0
has   "it knows what is installed"          "$out" "gitofish is installed on this server"
has   "and installs again"                  "$out" "install again the binary"
eq    "the record is unchanged"             ( sum_of /etc/gitofish/installed.yml ) $before
nok   "no maintenance file left"            root test -e /run/gitofish-maintenance
ok    "a push"                              push_website v2
eq    "deployed"                            ( root cat /srv/gitofish/website/index.html ) v2


# ---- A repo added in the configuration: gitolite-admin's ---------------------------------------

echo "== a repo added in the configuration"

set out ( $install ( config --repo blog ) 2>&1 )
ok    "the installer"                       test $status -eq 0
has   "repos are ignored, with a notice"    "$out" "ignore content.repos: after the install, repos and admins are managed in gitolite-admin"
nok   "no repo blog"                        root test -e /home/gitcontent/repositories/blog.git
eq    "the record keeps the repos"          ( sum_of /etc/gitofish/installed.yml ) $before


# ---- What can't change -------------------------------------------------------------------------

echo "== a changed file_owner"

set out ( $install ( config --file-owner web ) 2>&1 )
nok   "refused"                             test $status -eq 0
has   "it says what"                        "$out" "content.file_owner: installed as 'content', the configuration says 'web'"
has   "and that nothing changed"            "$out" "Nothing was changed"
nok   "no user web"                         root getent passwd web
eq    "the record is unchanged"             ( sum_of /etc/gitofish/installed.yml ) $before


echo "== no binary: the placeholder would replace it"

set out ( $install ( config --binary "" ) 2>&1 )
nok   "refused"                             test $status -eq 0
has   "it says why"                         "$out" "the placeholder would replace it"


echo "== a sudoers file edited by hand"

root_sh "echo '# a quick fix' >> /etc/sudoers.d/gitofish"

set out ( $install ( config ) 2>&1 )
nok   "refused"                             test $status -eq 0
has   "it lists the file"                   "$out" "  /etc/sudoers.d/gitofish"
has   "the file keeps the edit"             ( root cat /etc/sudoers.d/gitofish | string collect ) "# a quick fix"
nok   "no maintenance file left"            root test -e /run/gitofish-maintenance

root rm /etc/sudoers.d/gitofish

set out ( $install ( config ) 2>&1 )
ok    "removed, it is written again"        test $status -eq 0
hasnt "without the edit"                    ( root cat /etc/sudoers.d/gitofish | string collect ) "# a quick fix"
eq    "as it was"                           ( stat_of /etc/sudoers.d/gitofish ) "root:root:440"
ok    "a push"                              push_website v3


# ---- Adding the etc module ---------------------------------------------------------------------

echo "== --dry-run with etc added"

set out ( $install --dry-run ( config --etc ) 2>&1 )
ok    "the dry run"                         test $status -eq 0
has   "the plan adds the module"            "$out" "add the etc module"
has   "it changes nothing"                  "$out" "Dry run: the checks passed, nothing changed"
nok   "no user gitetc"                      root getent passwd gitetc


echo "== etc added, stopped halfway"

# A mode no rule can express stops `gitofish adopt`, after the etc module's user, gitolite instance and
# gitfile (spec §6.9 I2).
#
root chmod 0666 /etc/hostname

set out ( $install ( config --etc ) 2>&1 )
nok   "the installer stops"                 test $status -eq 0
has   "in the adoption"                     "$out" "/etc/hostname (0666)"
has   "the record says what it adds"        ( root cat /etc/gitofish/installed.yml | string collect ) "adding: [ etc ]"
nok   "no maintenance file left"            root test -e /run/gitofish-maintenance
ok    "a push to website"                   push_website v3b

root chmod 0644 /etc/hostname


echo "== etc added"

set out ( $install ( config --etc ) 2>&1 )
ok    "the installer"                       test $status -eq 0
has   "it finishes the run that stopped"    "$out" "it was adding: etc"
ok    "user gitetc"                         root test -d /home/gitetc
ok    "/etc adopted"                        root test -f /etc/.git
eq    "the website untouched"               ( root cat /srv/gitofish/website/index.html ) v3b

set --local subject ( root git --git-dir=/home/gitetc/repositories/etc.git log -1 --format=%s deploy )
has   "the installer commits its record"    "$subject" "gitofish installer: "
has   "the record has etc"                  ( root cat /etc/gitofish/installed.yml | string collect ) "\"/etc/sudoers.d/gitofish-etc\": \""
ok    "a push to website"                   push_website v4


# ---- An operation that holds a lock ------------------------------------------------------------

echo "== upgrading while an operation runs"

# A live process holds website's lock, as a push between PRE_GIT and POST_GIT would.
#
set --local holder ( root_sh \
	"sleep 120 < /dev/null > /dev/null 2>&1 &" \
	"pid=\$!" \
	"start=\$( sed 's/.*) //' /proc/\$pid/stat | cut -d ' ' -f 20 )" \
	"echo \"\$pid \$start\" > /var/lib/gitofish/website.lock" \
	"echo \$pid" )

# In the background, with its status in a file: fish's `wait` doesn't give it.
#
fish --no-config --command "$install "( config --etc )" > $work/upgrade.out 2>&1; echo \$status > $work/upgrade.status" &
set --local installer_pid $last_pid

for i in ( seq 60 )
	root test -e /run/gitofish-maintenance; and break
	sleep 1
end

ok    "the maintenance file is there"       root test -e /run/gitofish-maintenance

set out ( dev -C $work/website fetch --quiet origin 2>&1 )
has   "a fetch is refused"                  "$out" "gitofish is being upgraded on this server, try again in a minute"

sleep 3
ok    "the installer waits"                 kill -0 $installer_pid
has   "and says for what"                   ( cat $work/upgrade.out | string collect ) "waiting for: website (process $holder)"

root kill $holder

for i in ( seq 120 )
	test -e $work/upgrade.status; and break
	sleep 1
end

eq    "the installer goes on"               ( cat $work/upgrade.status ) 0
nok   "the maintenance file is gone"        root test -e /run/gitofish-maintenance
ok    "a push"                              push_website v5


# ---- A new binary ------------------------------------------------------------------------------

echo "== a new binary"

# The same program with a byte appended: another file, as a new build would be.
#
cp $binary $work/gitofish-new
printf '\n' >> $work/gitofish-new

set --local old_sum ( sum_of /usr/local/lib/gitofish/gitofish )

# First an upgrade that stops after it wrote the binary: the server configuration can't be replaced.
# The next run must not take the new binary for a file changed by hand (spec §6.9 I4).
#
root chattr +i /etc/gitofish/gitofish.yml

set out ( $install ( config --etc --binary $work/gitofish-new ) 2>&1 )
nok   "an upgrade that stops"               test $status -eq 0
eq    "after the binary"                    ( sum_of /usr/local/lib/gitofish/gitofish ) ( sha256sum $work/gitofish-new | string split --fields 1 ' ' )

root chattr -i /etc/gitofish/gitofish.yml

set out ( $install ( config --etc --binary $work/gitofish-new ) 2>&1 )
ok    "the installer"                       test $status -eq 0
hasnt "the binary isn't changed by hand"    "$out" "changed since the last install"
eq    "the binary is the new one"           ( sum_of /usr/local/lib/gitofish/gitofish ) ( sha256sum $work/gitofish-new | string split --fields 1 ' ' )
has   "the record has its hash"             ( root cat /etc/gitofish/installed.yml | string collect ) ( sha256sum $work/gitofish-new | string split --fields 1 ' ' )
eq    "owner and mode"                      ( stat_of /usr/local/lib/gitofish/gitofish ) "root:gitofish:750"
ok    "a push"                              push_website v6
eq    "deployed"                            ( root cat /srv/gitofish/website/index.html ) v6

set subject ( root git --git-dir=/home/gitetc/repositories/etc.git log -1 --format=%s deploy )
has   "the record change is the installer's commit" "$subject" "gitofish installer: "



# ---- The periodic check (spec §9) --------------------------------------------------------------

echo "== the periodic check"

# The notify command: writes its subject and stdin to a file per repo.
#
root_sh "printf '%s\\n' '#!/bin/sh' '{ echo \"subject: \$1\"; cat; } >> /tmp/gitofish-notify-\$GITOFISH_REPO.txt' > /usr/local/bin/notify-test" \
	"chmod 0755 /usr/local/bin/notify-test" \
	"rm -f /tmp/gitofish-notify-*.txt"

set out ( $install ( config --etc --watch ) 2>&1 )
ok    "the installer, watch added"          test $status -eq 0
has   "the plan says so"                    "$out" "change watch: 'false' → 'true'"
eq    "the content timer is enabled"        ( root systemctl is-enabled gitofish-watch-content.timer ) enabled
eq    "it runs"                             ( root systemctl is-active  gitofish-watch-content.timer ) active
eq    "the etc timer too"                   ( root systemctl is-active  gitofish-watch-etc.timer     ) active
has   "notify in the server configuration"  ( root cat /etc/gitofish/gitofish.yml | string collect ) 'notify: {"run": ["/usr/local/bin/notify-test", "{subject}"]'

# Changes nobody pushes or fetches for: the service, started by hand instead of by the timer.
#
root_sh "echo dropped > /srv/gitofish/website/dropped.php" "echo dropped > /etc/gitofish-dropped.conf"

ok    "the content check"                   root systemctl start gitofish-watch-content.service
ok    "the etc check"                       root systemctl start gitofish-watch-etc.service

eq    "website: a SECURITY commit"          ( root git --git-dir=/home/gitcontent/repositories/website.git log -1 --format=%s deploy ) "SECURITY: New/Modified files appeared on server"
eq    "etc: a SECURITY commit"              ( root git --git-dir=/home/gitetc/repositories/etc.git log -1 --format=%s deploy )         "SECURITY: New/Modified files appeared on server"

set --local sent ( root cat /tmp/gitofish-notify-website.txt | string collect )
has   "website: notified"                   "$sent" "subject: gitofish: server changes in website on "
has   "with the file"                       "$sent" "  A dropped.php"
has   "root owns it: notified"              "$sent" "subject: gitofish: files not owned by the file owner in website on "
has   "with its owner"                      "$sent" "  dropped.php (root)"

set sent ( root cat /tmp/gitofish-notify-etc.txt | string collect )
has   "etc: notified"                       "$sent" "subject: gitofish: server changes in etc on "
has   "with the file"                       "$sent" "  A gitofish-dropped.conf"

# Nothing new: nothing sent.
#
root rm /tmp/gitofish-notify-website.txt
ok    "again"                               root systemctl start gitofish-watch-content.service
nok   "nothing sent"                        root test -e /tmp/gitofish-notify-website.txt

set out ( $install ( config --etc ) 2>&1 )
ok    "the installer, watch removed"        test $status -eq 0
nok   "the content timer is gone"           root test -e /etc/systemd/system/gitofish-watch-content.timer
nok   "the etc timer too"                   root test -e /etc/systemd/system/gitofish-watch-etc.timer


rm -rf $work

echo
test $failures -eq 0; and echo "All passed."; or echo "$failures failed."
exit $failures
